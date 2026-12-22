//! RecoverX native engine executable.
//!
//! Modes:
//!   recoverx-engine serve     NDJSON request/response protocol over stdio
//!   recoverx-engine info      Print engine information JSON
//!   recoverx-engine devices   Print discovered devices JSON
//!   recoverx-engine --version

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use recoverx_core::cancel::ScanControl;
use recoverx_core::device::{AccessState, Device, DeviceKind, FileSystemInfo};
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::device_manager::DeviceManager;
use recoverx_core::modules::disk_imager::{DiskImager, ImageOptions};
use recoverx_core::modules::deep_scanner::DeepScanner;
use recoverx_core::modules::filesystem_detector::FileSystemDetector;
use recoverx_core::modules::quick_scanner::QuickScanner;
use recoverx_core::modules::partition_scanner::PartitionScanner;
use recoverx_core::modules::quick_scanner::{
    FileKind, RecoverableFile, ScanOptions, ScanProgress, ScanResult,
};
use recoverx_core::modules::recovery_exporter::RecoveryOptions;
use recoverx_core::modules::signature_scanner::{CarvingMode, SignatureScanOptions};
use recoverx_core::protocol::{
    DeviceGetParams, DeviceListResponse, EngineInfo, EngineRequest, PROTOCOL_VERSION,
};
use recoverx_core::safety::validate_destination;
use recoverx_recovery::{
    carve_detailed, read_file_prefix, DeepScannerImpl, MbrGptScanner, OnDiskFileSystemDetector,
    QuickScannerImpl, ReadOnlyDiskImager, SafeRecoveryExporter,
};
use recoverx_platform::{create_device_manager, create_smart_monitor, is_elevated, open_path_read_only};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::{mpsc, oneshot};

const MAX_PREVIEW_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_PREVIEW_BYTES: usize = 1024 * 1024;
const DEFAULT_IMAGE_BLOCK_SIZE: u32 = 1024 * 1024;
const MAX_SESSIONS: usize = 8;

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum EngineResponse {
    Success { id: String, result: Value },
    Error { id: String, error: recoverx_core::EngineErrorPayload },
}

impl EngineResponse {
    fn error(id: impl Into<String>, error: RecoverxError) -> Self {
        Self::Error {
            id: id.into(),
            error: error.to_payload(),
        }
    }

    fn error_with_code(id: impl Into<String>, code: &str, message: impl Into<String>) -> Self {
        Self::Error {
            id: id.into(),
            error: recoverx_core::EngineErrorPayload {
                code: code.to_string(),
                message: message.into(),
                details: None,
                recoverable: false,
            },
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[recoverx-engine] fatal: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("serve");

    match command {
        "serve" => serve().await,
        "info" => {
            let info = EngineInfo::current(is_elevated());
            println!(
                "{}",
                serde_json::to_string_pretty(&info)
                    .map_err(|error| RecoverxError::Other(error.to_string()))?
            );
            Ok(())
        }
        "devices" => {
            let manager = create_device_manager();
            let devices = manager.list_devices()?;
            let response = DeviceListResponse {
                devices,
                platform: manager.platform(),
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&response)
                    .map_err(|error| RecoverxError::Other(error.to_string()))?
            );
            Ok(())
        }
        "--version" | "-V" => {
            println!("recoverx-engine {} (protocol {})", env!("CARGO_PKG_VERSION"), PROTOCOL_VERSION);
            Ok(())
        }
        "--help" | "-h" | "help" => {
            println!(
                "RecoverX Native Engine {}\n\nUSAGE:\n  recoverx-engine serve     Run NDJSON protocol server over stdio\n  recoverx-engine info      Print engine information\n  recoverx-engine devices   List discovered block devices\n  recoverx-engine --version Print version",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        other => Err(RecoverxError::InvalidArgument(format!(
            "unknown command '{other}'. Run with --help for usage."
        ))),
    }
}

#[derive(Clone)]
struct StdoutSink {
    tx: mpsc::UnboundedSender<String>,
}

impl StdoutSink {
    fn send_json<T: Serialize>(&self, value: &T) {
        if let Ok(line) = serde_json::to_string(value) {
            let _ = self.tx.send(line);
        }
    }

    fn emit_event<T: Serialize>(&self, event_type: &str, request_id: Option<&str>, payload: &T) {
        let payload = serde_json::to_value(payload).unwrap_or(Value::Null);
        self.emit_event_value(event_type, request_id, payload);
    }

    fn emit_event_value(&self, event_type: &str, request_id: Option<&str>, payload: Value) {
        let message = json!({
            "event": {
                "type": event_type,
                "requestId": request_id,
                "payload": payload
            }
        });
        self.send_json(&message);
    }
}

struct ScanSession {
    scan_id: String,
    device: Device,
    reader_path: String,
    reader_size: u64,
    files: Vec<RecoverableFile>,
}

impl ScanSession {
    fn file(&self, file_id: &str) -> Option<&RecoverableFile> {
        self.files.iter().find(|file| file.id == file_id)
    }
}

struct SessionStore {
    map: HashMap<String, Arc<ScanSession>>,
    order: VecDeque<String>,
}

impl SessionStore {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn insert(&mut self, session: ScanSession) {
        let id = session.scan_id.clone();
        while self.map.len() >= MAX_SESSIONS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
        self.map.insert(id.clone(), Arc::new(session));
        self.order.push_back(id);
    }

    fn get(&self, scan_id: &str) -> Option<Arc<ScanSession>> {
        self.map.get(scan_id).cloned()
    }
}

struct ServerContext {
    manager: Arc<dyn DeviceManager>,
    info: EngineInfo,
    sink: StdoutSink,
    operations: StdMutex<HashMap<String, Arc<AtomicBool>>>,
    sessions: StdMutex<SessionStore>,
    images: StdMutex<Vec<Device>>,
    response_gates: StdMutex<Vec<oneshot::Sender<()>>>,
    tasks: StdMutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl ServerContext {
    fn new(manager: Arc<dyn DeviceManager>, info: EngineInfo, sink: StdoutSink) -> Self {
        Self {
            manager,
            info,
            sink,
            operations: StdMutex::new(HashMap::new()),
            sessions: StdMutex::new(SessionStore::new()),
            images: StdMutex::new(Vec::new()),
            response_gates: StdMutex::new(Vec::new()),
            tasks: StdMutex::new(Vec::new()),
        }
    }

    fn find_image(&self, device_id: &str) -> Option<Device> {
        self.images
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .find(|device| device.id == device_id)
            .cloned()
    }

    fn opened_images(&self) -> Vec<Device> {
        self.images
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn remember_image(&self, device: Device) {
        let mut images = self
            .images
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = images.iter_mut().find(|entry| entry.id == device.id) {
            *existing = device;
        } else {
            images.push(device);
        }
    }

    fn register_operation(&self, operation_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.operations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(operation_id.to_string(), Arc::clone(&flag));
        flag
    }

    fn finish_operation(&self, operation_id: &str) {
        self.operations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(operation_id);
    }

    fn cancel_operation(&self, operation_id: &str) -> bool {
        let operations = self
            .operations
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(flag) = operations.get(operation_id) {
            flag.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    fn cancel_all_operations(&self) {
        let operations = self
            .operations
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for flag in operations.values() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn add_gate(&self, gate: oneshot::Sender<()>) {
        self.response_gates
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(gate);
    }

    fn release_response_gates(&self) {
        let gates: Vec<oneshot::Sender<()>> = {
            let mut guard = self
                .response_gates
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            guard.drain(..).collect()
        };
        for gate in gates {
            let _ = gate.send(());
        }
    }

    fn track_task(&self, handle: tokio::task::JoinHandle<()>) {
        let mut tasks = self
            .tasks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        tasks.retain(|task| !task.is_finished());
        tasks.push(handle);
    }

    fn abort_tasks(&self) {
        let handles: Vec<tokio::task::JoinHandle<()>> = {
            let mut tasks = self
                .tasks
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            tasks.drain(..).collect()
        };
        for handle in handles {
            handle.abort();
        }
    }
}

struct EngineScanControl {
    operation_id: String,
    cancelled: Arc<AtomicBool>,
    sink: StdoutSink,
}

impl ScanControl for EngineScanControl {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn report_progress(&self, progress: ScanProgress) {
        self.sink
            .emit_event("operation.progress", Some(&self.operation_id), &progress);
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeviceOnlyParams {
    device_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenImageParams {
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FilesystemDetectParams {
    device_id: String,
    #[serde(default)]
    partition_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ScanMode {
    Quick,
    Deep,
    Signature,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScanStartParams {
    device_id: String,
    #[serde(default)]
    partition_id: Option<String>,
    mode: ScanMode,
    #[serde(default)]
    include_directories: bool,
    #[serde(default)]
    carving_mode: Option<CarvingMode>,
    #[serde(default)]
    max_file_size_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OperationCancelParams {
    operation_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecoveryPreviewParams {
    scan_id: String,
    file_id: String,
    #[serde(default)]
    max_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecoveryExportParams {
    scan_id: String,
    file_ids: Vec<String>,
    destination: String,
    #[serde(default)]
    preserve_directory_structure: Option<bool>,
    #[serde(default)]
    overwrite_existing: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImagingStartParams {
    device_id: String,
    #[serde(default)]
    partition_id: Option<String>,
    destination: String,
    #[serde(default)]
    block_size: Option<u64>,
    #[serde(default)]
    verify_after_write: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationStarted {
    operation_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FilesystemDetectionResponse {
    filesystem: Option<FileSystemInfo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewResponse {
    scan_id: String,
    file_id: String,
    name: String,
    kind: FileKind,
    size_bytes: u64,
    mime_type: String,
    encoding: &'static str,
    data_base64: String,
    bytes_returned: u64,
    truncated: bool,
}

async fn serve() -> Result<()> {
    let manager: Arc<dyn DeviceManager> = Arc::from(create_device_manager());
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let sink = StdoutSink { tx: tx.clone() };
    let context = Arc::new(ServerContext::new(
        manager,
        EngineInfo::current(is_elevated()),
        sink.clone(),
    ));

    let writer = tokio::spawn(async move {
        let mut writer = BufWriter::new(tokio::io::stdout());
        while let Some(line) = rx.recv().await {
            if writer.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            if writer.write_all(b"\n").await.is_err() {
                break;
            }
            if writer.flush().await.is_err() {
                break;
            }
        }
    });

    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();

    loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(error) => {
                eprintln!("[recoverx-engine] stdin read error: {error}");
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = process_line(Arc::clone(&context), trimmed).await;
        context.sink.send_json(&response);
        context.release_response_gates();
    }

    // Graceful shutdown: signal running operations, abort their waiters and
    // flush already-queued response lines before the process exits.
    context.cancel_all_operations();
    context.abort_tasks();
    context.release_response_gates();
    drop(tx);
    drop(context);
    let _ = tokio::time::timeout(std::time::Duration::from_millis(400), writer).await;
    Ok(())
}

async fn process_line(context: Arc<ServerContext>, line: &str) -> EngineResponse {
    let raw: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return EngineResponse::error_with_code(
                "",
                "INVALID_JSON",
                format!("Request is not valid JSON: {error}"),
            );
        }
    };
    let id = raw
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let request: EngineRequest = match serde_json::from_value(raw) {
        Ok(request) => request,
        Err(error) => {
            return EngineResponse::error_with_code(
                id,
                "INVALID_REQUEST",
                format!("Request does not match protocol contract: {error}"),
            );
        }
    };

    handle_request(Arc::clone(&context), request).await
}

async fn handle_request(context: Arc<ServerContext>, request: EngineRequest) -> EngineResponse {
    let id = request.id.clone();
    match request.method.as_str() {
        "engine.info" => {
            if !is_empty_object(&request.params) {
                return EngineResponse::error(
                    id,
                    RecoverxError::InvalidArgument("engine.info expects an empty object".to_string()),
                );
            }
            match serde_json::to_value(&context.info) {
                Ok(result) => EngineResponse::Success { id, result },
                Err(error) => EngineResponse::error(
                    id,
                    RecoverxError::Other(format!("could not serialize engine info: {error}")),
                ),
            }
        }
        "devices.list" => {
            if !is_empty_object(&request.params) {
                return EngineResponse::error(
                    id,
                    RecoverxError::InvalidArgument("devices.list expects an empty object".to_string()),
                );
            }
            let manager = Arc::clone(&context.manager);
            let joined = tokio::task::spawn_blocking(move || manager.list_devices()).await;
            match joined {
                Ok(Ok(mut devices)) => {
                    for image in context.opened_images() {
                        if !devices.iter().any(|device| device.id == image.id) {
                            devices.push(image);
                        }
                    }
                    let result = DeviceListResponse {
                        devices,
                        platform: context.manager.platform(),
                    };
                    match serde_json::to_value(&result) {
                        Ok(result) => EngineResponse::Success { id, result },
                        Err(error) => EngineResponse::error(
                            id,
                            RecoverxError::Other(format!("could not serialize devices: {error}")),
                        ),
                    }
                }
                Ok(Err(error)) => EngineResponse::error(id, error),
                Err(error) => EngineResponse::error(
                    id,
                    RecoverxError::Other(format!("device discovery task failed: {error}")),
                ),
            }
        }
        "devices.get" => {
            let params: DeviceGetParams = match serde_json::from_value(request.params) {
                Ok(params) => params,
                Err(error) => {
                    return EngineResponse::error(
                        id,
                        RecoverxError::InvalidArgument(format!("devices.get params invalid: {error}")),
                    );
                }
            };
            match load_device(&context, &params.id).await {
                Ok(device) => match serde_json::to_value(&device) {
                    Ok(result) => EngineResponse::Success { id, result },
                    Err(error) => EngineResponse::error(
                        id,
                        RecoverxError::Other(format!("could not serialize device: {error}")),
                    ),
                },
                Err(error) => EngineResponse::error(id, error),
            }
        }
        "images.open" => handle_images_open(context, id, request.params).await,
        "partitions.scan" => handle_partitions_scan(context, id, request.params).await,
        "filesystems.detect" => handle_filesystems_detect(context, id, request.params).await,
        "scan.start" => handle_scan_start(context, id, request.params).await,
        "operations.cancel" => handle_operation_cancel(context, id, request.params),
        "recovery.preview" => handle_recovery_preview(context, id, request.params).await,
        "recovery.export" => handle_recovery_export(context, id, request.params).await,
        "imaging.start" => handle_imaging_start(context, id, request.params).await,
        "smart.query" => handle_smart_query(context, id, request.params).await,
        other => EngineResponse::error_with_code(
            id,
            "METHOD_NOT_FOUND",
            format!("Unknown engine method '{other}'"),
        ),
    }
}

async fn load_device(context: &Arc<ServerContext>, device_id: &str) -> Result<Device> {
    if !is_valid_device_id(device_id) {
        return Err(RecoverxError::InvalidArgument(
            "device id contains invalid characters".to_string(),
        ));
    }
    if let Some(image) = context.find_image(device_id) {
        return Ok(image);
    }
    let manager = Arc::clone(&context.manager);
    let device_id = device_id.to_string();
    match tokio::task::spawn_blocking(move || manager.get_device(&device_id)).await {
        Ok(result) => result,
        Err(error) => Err(RecoverxError::Other(format!("device lookup task failed: {error}"))),
    }
}

fn image_id_for_path(path: &str) -> String {
    // Stable FNV-1a hash so reopening the same image reuses one device entry.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in path.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("image:disk:{hash:016x}")
}

async fn handle_images_open(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: OpenImageParams = match parse_params("images.open", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    let raw_path = params.path.trim().to_string();
    if raw_path.is_empty() || raw_path.len() > 4096 {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument(
                "Disk image path must be between 1 and 4096 characters".to_string(),
            ),
        );
    }
    let joined = tokio::task::spawn_blocking(move || -> Result<Device> {
        let canonical = std::fs::canonicalize(&raw_path).map_err(|error| {
            RecoverxError::InvalidArgument(format!(
                "Disk image '{raw_path}' does not exist or cannot be read: {error}"
            ))
        })?;
        let metadata = std::fs::metadata(&canonical).map_err(|error| {
            RecoverxError::io(format!("could not inspect disk image '{}'", canonical.display()), error)
        })?;
        if !metadata.is_file() {
            return Err(RecoverxError::InvalidArgument(
                "Only regular disk image files can be opened".to_string(),
            ));
        }
        let size_bytes = metadata.len();
        if size_bytes == 0 {
            return Err(RecoverxError::InvalidArgument(
                "Disk image is empty (0 bytes)".to_string(),
            ));
        }
        let path = canonical.to_string_lossy().to_string();
        let device_id = image_id_for_path(&path);
        // Prove the image opens read-only before exposing it as a device.
        let _probe = open_path_read_only(&device_id, &path, size_bytes)?;
        let name = canonical
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("disk-image")
            .to_string();
        Ok(Device {
            id: device_id,
            name,
            path,
            kind: DeviceKind::Disk,
            bus: "image".to_string(),
            vendor: None,
            model: Some("Disk image file".to_string()),
            serial: None,
            size_bytes,
            logical_sector_size: Some(512),
            physical_sector_size: Some(512),
            removable: false,
            read_only: true,
            system_disk: false,
            filesystem: None,
            mount_points: Vec::new(),
            access: AccessState::readable(),
            partitions: Vec::new(),
        })
    })
    .await;
    match joined {
        Ok(Ok(device)) => {
            context.remember_image(device.clone());
            match serde_json::to_value(&device) {
                Ok(result) => EngineResponse::Success { id, result },
                Err(error) => EngineResponse::error(
                    id,
                    RecoverxError::Other(format!("could not serialize disk image: {error}")),
                ),
            }
        }
        Ok(Err(error)) => EngineResponse::error(id, error),
        Err(error) => EngineResponse::error(
            id,
            RecoverxError::Other(format!("image open task failed: {error}")),
        ),
    }
}

fn resolve_target(device: &Device, partition_id: Option<&str>) -> Result<(String, String, u64)> {
    if let Some(partition_id) = partition_id {
        if !is_valid_device_id(partition_id) {
            return Err(RecoverxError::InvalidArgument(
                "partition id contains invalid characters".to_string(),
            ));
        }
        let partition = device
            .partitions
            .iter()
            .find(|partition| partition.id == partition_id)
            .ok_or_else(|| {
                RecoverxError::InvalidArgument(format!(
                    "Partition '{partition_id}' does not belong to device '{}'",
                    device.id
                ))
            })?;
        let size = if partition.size_bytes > 0 {
            partition.size_bytes
        } else {
            device.size_bytes
        };
        Ok((partition.id.clone(), partition.path.clone(), size))
    } else {
        Ok((device.id.clone(), device.path.clone(), device.size_bytes))
    }
}

async fn open_reader_for(
    target_id: String,
    path: String,
    size_bytes: u64,
) -> Result<Box<dyn BlockReader>> {
    match tokio::task::spawn_blocking(move || open_path_read_only(&target_id, &path, size_bytes))
        .await
    {
        Ok(result) => result,
        Err(error) => Err(RecoverxError::Other(format!(
            "opening read-only reader task failed: {error}"
        ))),
    }
}

fn parse_params<T: for<'de> Deserialize<'de>>(method: &str, params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|error| RecoverxError::InvalidArgument(format!("{method} params invalid: {error}")))
}

async fn handle_partitions_scan(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: DeviceOnlyParams = match parse_params("partitions.scan", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    let device = match load_device(&context, &params.device_id).await {
        Ok(device) => device,
        Err(error) => return EngineResponse::error(id, error),
    };
    let joined = tokio::task::spawn_blocking(move || {
        let mut reader = open_path_read_only(&device.id, &device.path, device.size_bytes)?;
        MbrGptScanner.scan(&mut *reader)
    })
    .await;
    match joined {
        Ok(Ok(table)) => match serde_json::to_value(&table) {
            Ok(result) => EngineResponse::Success { id, result },
            Err(error) => EngineResponse::error(
                id,
                RecoverxError::Other(format!("could not serialize partition table: {error}")),
            ),
        },
        Ok(Err(error)) => EngineResponse::error(id, error),
        Err(error) => EngineResponse::error(
            id,
            RecoverxError::Other(format!("partition table task failed: {error}")),
        ),
    }
}

async fn handle_filesystems_detect(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: FilesystemDetectParams = match parse_params("filesystems.detect", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    let device = match load_device(&context, &params.device_id).await {
        Ok(device) => device,
        Err(error) => return EngineResponse::error(id, error),
    };
    let (target_id, target_path, target_size) =
        match resolve_target(&device, params.partition_id.as_deref()) {
            Ok(target) => target,
            Err(error) => return EngineResponse::error(id, error),
        };
    let joined = tokio::task::spawn_blocking(move || {
        let mut reader = open_path_read_only(&target_id, &target_path, target_size)?;
        OnDiskFileSystemDetector.detect(&mut *reader)
    })
    .await;
    match joined {
        Ok(Ok(filesystem)) => {
            let response = FilesystemDetectionResponse { filesystem };
            match serde_json::to_value(&response) {
                Ok(result) => EngineResponse::Success { id, result },
                Err(error) => EngineResponse::error(
                    id,
                    RecoverxError::Other(format!(
                        "could not serialize filesystem detection: {error}"
                    )),
                ),
            }
        }
        Ok(Err(error)) => EngineResponse::error(id, error),
        Err(error) => EngineResponse::error(
            id,
            RecoverxError::Other(format!("filesystem detection task failed: {error}")),
        ),
    }
}

fn next_operation_id(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{prefix}-{}-{count}-{nanos}", std::process::id())
}

async fn handle_scan_start(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: ScanStartParams = match parse_params("scan.start", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    if let Some(max) = params.max_file_size_bytes {
        if max == 0 {
            return EngineResponse::error(
                id,
                RecoverxError::InvalidArgument(
                    "maxFileSizeBytes must be greater than zero".to_string(),
                ),
            );
        }
    }
    let device = match load_device(&context, &params.device_id).await {
        Ok(device) => device,
        Err(error) => return EngineResponse::error(id, error),
    };
    let (target_id, target_path, target_size) =
        match resolve_target(&device, params.partition_id.as_deref()) {
            Ok(target) => target,
            Err(error) => return EngineResponse::error(id, error),
        };
    let reader = match open_reader_for(target_id, target_path.clone(), target_size).await {
        Ok(reader) => reader,
        Err(error) => return EngineResponse::error(id, error),
    };
    let reader_size = reader.size_bytes();

    let operation_id = next_operation_id("scan");
    let flag = context.register_operation(&operation_id);
    let (gate_tx, gate_rx) = oneshot::channel::<()>();
    context.add_gate(gate_tx);

    let task_context = Arc::clone(&context);
    let task_operation_id = operation_id.clone();
    let task_device_id = device.id.clone();
    let task_partition_id = params.partition_id.clone();
    let mode = params.mode;
    let include_directories = params.include_directories;
    let carving_mode = params.carving_mode.unwrap_or(CarvingMode::Validated);
    let max_file_size = params.max_file_size_bytes;
    let session_reader_path = target_path;
    let session_reader_size = reader_size;

    let handle = tokio::spawn(async move {
        let _ = gate_rx.await;
        let control = EngineScanControl {
            operation_id: task_operation_id.clone(),
            cancelled: Arc::clone(&flag),
            sink: task_context.sink.clone(),
        };
        let scan_operation_id = task_operation_id.clone();
        let device_id_for_scan = task_device_id.clone();
        let partition_id_for_scan = task_partition_id.clone();
        let reader_size = session_reader_size;
        let joined = tokio::task::spawn_blocking(move || -> Result<ScanResult> {
            let mut reader = reader;
            let options = ScanOptions {
                device_id: device_id_for_scan.clone(),
                partition_id: partition_id_for_scan,
                start_offset_bytes: None,
                length_bytes: Some(reader_size),
                include_directories,
            };
            let mut result = match mode {
                ScanMode::Quick => QuickScannerImpl.scan(&mut *reader, &options, &control)?,
                ScanMode::Deep => DeepScannerImpl.scan(&mut *reader, &options, &control)?,
                ScanMode::Signature => {
                    let signature_options = SignatureScanOptions {
                        scan: options,
                        mode: carving_mode,
                        max_file_size_bytes: max_file_size,
                    };
                    let outcome = carve_detailed(&mut *reader, &signature_options, &control)?;
                    ScanResult {
                        scan_id: String::new(),
                        device_id: device_id_for_scan.clone(),
                        files: outcome.files.into_iter().map(|carved| carved.file).collect(),
                        cancelled: outcome.cancelled,
                        bytes_scanned: outcome.bytes_scanned,
                        elapsed_ms: outcome.elapsed_ms,
                    }
                }
            };
            result.scan_id = scan_operation_id;
            Ok(result)
        })
        .await;

        match joined {
            Ok(Ok(result)) => {
                let payload = serde_json::to_value(&result).unwrap_or(Value::Null);
                let session = ScanSession {
                    scan_id: result.scan_id.clone(),
                    device,
                    reader_path: session_reader_path,
                    reader_size: session_reader_size,
                    files: result.files,
                };
                task_context
                    .sessions
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(session);
                task_context.finish_operation(&task_operation_id);
                task_context.sink.emit_event_value(
                    "scan.completed",
                    Some(&task_operation_id),
                    payload,
                );
            }
            Ok(Err(error)) => {
                task_context.finish_operation(&task_operation_id);
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
            Err(error) => {
                task_context.finish_operation(&task_operation_id);
                let error = RecoverxError::Other(format!("scan task failed: {error}"));
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
        }
    });
    context.track_task(handle);

    EngineResponse::Success {
        id,
        result: serde_json::to_value(OperationStarted { operation_id }).unwrap_or(Value::Null),
    }
}

fn handle_operation_cancel(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: OperationCancelParams = match parse_params("operations.cancel", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    if params.operation_id.is_empty()
        || params.operation_id.len() > 256
        || !params
            .operation_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_' | '.' | '-'))
    {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument("operation id contains invalid characters".to_string()),
        );
    }
    if context.cancel_operation(&params.operation_id) {
        EngineResponse::Success {
            id,
            result: json!({ "cancelling": true }),
        }
    } else {
        EngineResponse::error(
            id,
            RecoverxError::InvalidArgument(format!(
                "No active operation with id '{}' (it may have already completed)",
                params.operation_id
            )),
        )
    }
}

async fn handle_recovery_preview(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: RecoveryPreviewParams = match parse_params("recovery.preview", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    if params.scan_id.is_empty() || params.scan_id.len() > 256 {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument("scanId is empty or too long".to_string()),
        );
    }
    if params.file_id.is_empty() || params.file_id.len() > 256 {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument("fileId is empty or too long".to_string()),
        );
    }
    let max_bytes = match params.max_bytes {
        None => DEFAULT_PREVIEW_BYTES,
        Some(value) if value == 0 || value as usize > MAX_PREVIEW_BYTES => {
            return EngineResponse::error(
                id,
                RecoverxError::InvalidArgument(format!(
                    "maxBytes must be between 1 and {MAX_PREVIEW_BYTES}"
                )),
            )
        }
        Some(value) => value as usize,
    };
    let session = {
        let sessions = context
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions.get(&params.scan_id)
    };
    let Some(session) = session else {
        return EngineResponse::error(
            id,
            RecoverxError::PreviewUnavailable(
                "The scan session is unknown or has expired. Run the scan again.".to_string(),
            ),
        );
    };
    let Some(file) = session.file(&params.file_id).cloned() else {
        return EngineResponse::error(
            id,
            RecoverxError::PreviewUnavailable(format!(
                "File '{}' is not part of scan session '{}'",
                params.file_id, params.scan_id
            )),
        );
    };
    if !file.preview_available && file.inline_data.is_none() && file.extents.is_empty() && file.size_bytes > 0
    {
        return EngineResponse::error(
            id,
            RecoverxError::PreviewUnavailable(format!(
                "No recoverable data extents remain for '{}'",
                file.name
            )),
        );
    }
    let reader_path = session.reader_path.clone();
    let reader_size = session.reader_size;
    let scan_id = session.scan_id.clone();
    let target_id = session.device.id.clone();
    let file_for_read = file.clone();
    let joined = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut reader = open_path_read_only(&target_id, &reader_path, reader_size)?;
        read_file_prefix(&mut *reader, &file_for_read, max_bytes)
    })
    .await;
    let bytes = match joined {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => return EngineResponse::error(id, error),
        Err(error) => {
            return EngineResponse::error(
                id,
                RecoverxError::Other(format!("preview task failed: {error}")),
            )
        }
    };
    let truncated = (bytes.len() as u64) < file.size_bytes;
    let response = PreviewResponse {
        scan_id,
        file_id: file.id.clone(),
        name: file.name.clone(),
        kind: file.kind,
        size_bytes: file.size_bytes,
        mime_type: mime_type_for(&file.name, file.kind).to_string(),
        encoding: "base64",
        data_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
        bytes_returned: bytes.len() as u64,
        truncated,
    };
    match serde_json::to_value(&response) {
        Ok(result) => EngineResponse::Success { id, result },
        Err(error) => EngineResponse::error(
            id,
            RecoverxError::Other(format!("could not serialize preview response: {error}")),
        ),
    }
}

fn mime_type_for(name: &str, kind: FileKind) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "log" | "md" | "csv" | "json" | "xml" | "html" | "htm" | "ini" | "toml" | "rs"
        | "ts" | "js" | "css" | "yml" | "yaml" => "text/plain",
        "sqlite" | "db" => "application/vnd.sqlite3",
        "zip" => "application/zip",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        _ => match kind {
            FileKind::Image => "image/*",
            FileKind::Document => "text/plain",
            FileKind::Video => "video/*",
            FileKind::Audio => "audio/*",
            FileKind::Archive => "application/zip",
            _ => "application/octet-stream",
        },
    }
}

async fn handle_recovery_export(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: RecoveryExportParams = match parse_params("recovery.export", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    if params.file_ids.is_empty() || params.file_ids.len() > 100_000 {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument(
                "Select at least one file and no more than 100000 files per export".to_string(),
            ),
        );
    }
    if params.destination.is_empty() {
        return EngineResponse::error(
            id,
            RecoverxError::DestinationRejected("Destination path is empty".to_string()),
        );
    }
    let session = {
        let sessions = context
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions.get(&params.scan_id)
    };
    let Some(session) = session else {
        return EngineResponse::error(
            id,
            RecoverxError::InvalidArgument(
                "The scan session is unknown or has expired. Run the scan again.".to_string(),
            ),
        );
    };
    let mut selected: Vec<RecoverableFile> = Vec::with_capacity(params.file_ids.len());
    for file_id in &params.file_ids {
        let Some(file) = session.file(file_id) else {
            return EngineResponse::error(
                id,
                RecoverxError::InvalidArgument(format!(
                    "File '{}' is not part of scan session '{}'",
                    file_id, params.scan_id
                )),
            );
        };
        selected.push(file.clone());
    }

    let destination = PathBuf::from(&params.destination);
    let validation = match validate_destination(&session.device, &destination) {
        Ok(validation) => validation,
        Err(error) => return EngineResponse::error(id, error),
    };
    let canonical_destination = validation.canonical_path;
    let options = RecoveryOptions {
        destination: canonical_destination,
        preserve_directory_structure: params.preserve_directory_structure.unwrap_or(true),
        overwrite_existing: params.overwrite_existing.unwrap_or(false),
    };
    let reader_path = session.reader_path.clone();
    let reader_size = session.reader_size;
    let target_id = session.device.id.clone();
    let reader = match open_reader_for(target_id, reader_path, reader_size).await {
        Ok(reader) => reader,
        Err(error) => return EngineResponse::error(id, error),
    };

    let operation_id = next_operation_id("export");
    let flag = context.register_operation(&operation_id);
    let (gate_tx, gate_rx) = oneshot::channel::<()>();
    context.add_gate(gate_tx);

    let task_context = Arc::clone(&context);
    let task_operation_id = operation_id.clone();
    let handle = tokio::spawn(async move {
        let _ = gate_rx.await;
        let control = EngineScanControl {
            operation_id: task_operation_id.clone(),
            cancelled: Arc::clone(&flag),
            sink: task_context.sink.clone(),
        };
        let joined = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut reader = reader;
            SafeRecoveryExporter.export_with_control(&mut *reader, &selected, &options, &control)
        })
        .await;
        match joined {
            Ok(Ok(report)) => {
                task_context.finish_operation(&task_operation_id);
                task_context
                    .sink
                    .emit_event("recovery.completed", Some(&task_operation_id), &report);
            }
            Ok(Err(error)) => {
                task_context.finish_operation(&task_operation_id);
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
            Err(error) => {
                task_context.finish_operation(&task_operation_id);
                let error = RecoverxError::Other(format!("export task failed: {error}"));
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
        }
    });
    context.track_task(handle);

    EngineResponse::Success {
        id,
        result: serde_json::to_value(OperationStarted { operation_id }).unwrap_or(Value::Null),
    }
}

fn validate_image_destination(device: &Device, destination: &str) -> Result<PathBuf> {
    if destination.trim().is_empty() {
        return Err(RecoverxError::DestinationRejected(
            "Image destination path is empty".to_string(),
        ));
    }
    let path = PathBuf::from(destination);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty() && name != "." && name != "..")
        .ok_or_else(|| {
            RecoverxError::DestinationRejected(
                "Image destination must include a filename inside an existing directory".to_string(),
            )
        })?;
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let parent_validation = validate_destination(device, &parent)?;
    let final_path = parent_validation.canonical_path.join(&file_name);
    if final_path == PathBuf::from(&device.path) {
        return Err(RecoverxError::DestinationRejected(
            "Image destination must not be the source device".to_string(),
        ));
    }
    for partition in &device.partitions {
        if final_path == PathBuf::from(&partition.path) {
            return Err(RecoverxError::DestinationRejected(
                "Image destination must not be a source partition".to_string(),
            ));
        }
    }
    if final_path.exists() {
        return Err(RecoverxError::DestinationRejected(format!(
            "Image destination '{}' already exists; choose a new filename",
            final_path.display()
        )));
    }
    Ok(final_path)
}

async fn handle_imaging_start(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: ImagingStartParams = match parse_params("imaging.start", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    let block_size = match params.block_size {
        None => DEFAULT_IMAGE_BLOCK_SIZE,
        Some(value) => {
            if value < 512 || value > 16 * 1024 * 1024 || value % 512 != 0 || value > u32::MAX as u64 {
                return EngineResponse::error(
                    id,
                    RecoverxError::InvalidArgument(
                        "blockSize must be a multiple of 512 between 512 and 16777216".to_string(),
                    ),
                );
            }
            value as u32
        }
    };
    let device = match load_device(&context, &params.device_id).await {
        Ok(device) => device,
        Err(error) => return EngineResponse::error(id, error),
    };
    let (target_id, target_path, target_size) =
        match resolve_target(&device, params.partition_id.as_deref()) {
            Ok(target) => target,
            Err(error) => return EngineResponse::error(id, error),
        };
    let destination = match validate_image_destination(&device, &params.destination) {
        Ok(path) => path,
        Err(error) => return EngineResponse::error(id, error),
    };
    let reader = match open_reader_for(target_id, target_path, target_size).await {
        Ok(reader) => reader,
        Err(error) => return EngineResponse::error(id, error),
    };

    let operation_id = next_operation_id("image");
    let flag = context.register_operation(&operation_id);
    let (gate_tx, gate_rx) = oneshot::channel::<()>();
    context.add_gate(gate_tx);

    let options = ImageOptions {
        destination,
        block_size,
        verify_after_write: params.verify_after_write.unwrap_or(true),
    };
    let task_context = Arc::clone(&context);
    let task_operation_id = operation_id.clone();
    let handle = tokio::spawn(async move {
        let _ = gate_rx.await;
        let control = EngineScanControl {
            operation_id: task_operation_id.clone(),
            cancelled: Arc::clone(&flag),
            sink: task_context.sink.clone(),
        };
        let joined = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut reader = reader;
            ReadOnlyDiskImager.image(&mut *reader, &options, &control)
        })
        .await;
        match joined {
            Ok(Ok(report)) => {
                task_context.finish_operation(&task_operation_id);
                task_context
                    .sink
                    .emit_event("imaging.completed", Some(&task_operation_id), &report);
            }
            Ok(Err(error)) => {
                task_context.finish_operation(&task_operation_id);
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
            Err(error) => {
                task_context.finish_operation(&task_operation_id);
                let error = RecoverxError::Other(format!("imaging task failed: {error}"));
                task_context
                    .sink
                    .emit_event("operation.failed", Some(&task_operation_id), &error.to_payload());
            }
        }
    });
    context.track_task(handle);

    EngineResponse::Success {
        id,
        result: serde_json::to_value(OperationStarted { operation_id }).unwrap_or(Value::Null),
    }
}

async fn handle_smart_query(
    context: Arc<ServerContext>,
    id: String,
    params: Value,
) -> EngineResponse {
    let params: DeviceOnlyParams = match parse_params("smart.query", params) {
        Ok(params) => params,
        Err(error) => return EngineResponse::error(id, error),
    };
    let device = match load_device(&context, &params.device_id).await {
        Ok(device) => device,
        Err(error) => return EngineResponse::error(id, error),
    };
    let joined = tokio::task::spawn_blocking(move || {
        let monitor = create_smart_monitor(&device.id, &device.path);
        monitor.query(&device.id)
    })
    .await;
    match joined {
        Ok(Ok(report)) => match serde_json::to_value(&report) {
            Ok(result) => EngineResponse::Success { id, result },
            Err(error) => EngineResponse::error(
                id,
                RecoverxError::Other(format!("could not serialize SMART report: {error}")),
            ),
        },
        Ok(Err(error)) => EngineResponse::error(id, error),
        Err(error) => EngineResponse::error(
            id,
            RecoverxError::Other(format!("SMART query task failed: {error}")),
        ),
    }
}

fn is_empty_object(value: &Value) -> bool {
    matches!(value, Value::Null)
        || value.as_object().map(|object| object.is_empty()).unwrap_or(false)
}

fn is_valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_' | '.' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use recoverx_core::device::Platform;
    use recoverx_core::modules::smart_monitor::{SmartHealth, SmartReport};
    use serde_json::json;

    fn test_context_with_sink() -> (Arc<ServerContext>, mpsc::UnboundedReceiver<String>) {
        let manager: Arc<dyn DeviceManager> = Arc::from(create_device_manager());
        let (tx, rx) = mpsc::unbounded_channel();
        let context = Arc::new(ServerContext::new(
            manager,
            EngineInfo::current(false),
            StdoutSink { tx },
        ));
        (context, rx)
    }

    fn test_context() -> Arc<ServerContext> {
        test_context_with_sink().0
    }

    #[tokio::test]
    async fn engine_info_request_returns_info() {
        let response = handle_request(
            test_context(),
            EngineRequest {
                id: "1".into(),
                method: "engine.info".into(),
                params: json!({}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["id"], "1");
        assert_eq!(value["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(value["result"]["platform"], Platform::current().as_str());
    }

    #[tokio::test]
    async fn unknown_method_returns_structured_error() {
        let response = handle_request(
            test_context(),
            EngineRequest {
                id: "2".into(),
                method: "recovery.magic".into(),
                params: json!({}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["error"]["code"], "METHOD_NOT_FOUND");
    }

    #[tokio::test]
    async fn invalid_device_id_is_rejected() {
        let response = handle_request(
            test_context(),
            EngineRequest {
                id: "3".into(),
                method: "devices.get".into(),
                params: json!({ "id": "../../etc/passwd" }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["error"]["code"], "INVALID_ARGUMENT");
    }

    #[tokio::test]
    async fn missing_device_returns_device_not_found() {
        let response = handle_request(
            test_context(),
            EngineRequest {
                id: "4".into(),
                method: "devices.get".into(),
                params: json!({ "id": "linux:disk:does-not-exist" }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["error"]["code"], "DEVICE_NOT_FOUND");
    }

    #[tokio::test]
    async fn devices_list_returns_valid_contract() {
        let response = handle_request(
            test_context(),
            EngineRequest {
                id: "5".into(),
                method: "devices.list".into(),
                params: json!({}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["id"], "5");
        assert!(value["result"]["devices"].is_array());
        assert_eq!(value["result"]["platform"], Platform::current().as_str());
    }

    #[tokio::test]
    async fn new_methods_validate_params_and_unknown_sessions() {
        let context = test_context();
        let cases = [
            ("partitions.scan", json!({"deviceId": "bad id"}), "INVALID_ARGUMENT"),
            (
                "scan.start",
                json!({"deviceId": "linux:disk:missing", "mode": "quick"}),
                "DEVICE_NOT_FOUND",
            ),
            (
                "scan.start",
                json!({"deviceId": "linux:disk:missing", "mode": "nonsense"}),
                "INVALID_ARGUMENT",
            ),
            (
                "recovery.preview",
                json!({"scanId": "missing", "fileId": "f000000"}),
                "PREVIEW_UNAVAILABLE",
            ),
            (
                "operations.cancel",
                json!({"operationId": "does-not-exist"}),
                "INVALID_ARGUMENT",
            ),
            (
                "smart.query",
                json!({"deviceId": "linux:disk:missing"}),
                "DEVICE_NOT_FOUND",
            ),
        ];
        for (index, (method, params, expected)) in cases.into_iter().enumerate() {
            let response = handle_request(
                Arc::clone(&context),
                EngineRequest {
                    id: format!("case-{index}"),
                    method: method.into(),
                    params,
                },
            )
            .await;
            let value = serde_json::to_value(response).unwrap();
            assert_eq!(value["error"]["code"], expected, "method {method}");
        }
    }

    #[tokio::test]
    async fn preview_reads_real_bytes_from_scan_session() {
        use recoverx_core::device::AccessState;
        use recoverx_core::modules::quick_scanner::{FileExtent, Recoverability};

        let (context, _rx) = test_context_with_sink();
        let dir = std::env::temp_dir().join(format!("recoverx-engine-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let image_path = dir.join("source.img");
        std::fs::write(&image_path, b"0123456789ABCDEF").unwrap();

        let device = Device {
            id: "test:disk:preview".into(),
            name: "preview".into(),
            path: image_path.to_string_lossy().to_string(),
            kind: recoverx_core::device::DeviceKind::Disk,
            bus: "test".into(),
            vendor: None,
            model: None,
            serial: None,
            size_bytes: 16,
            logical_sector_size: Some(512),
            physical_sector_size: Some(512),
            removable: true,
            read_only: false,
            system_disk: false,
            filesystem: None,
            mount_points: Vec::new(),
            access: AccessState::readable(),
            partitions: Vec::new(),
        };
        let file = RecoverableFile {
            id: "f000000".into(),
            name: "hello.txt".into(),
            original_path: Some("/hello.txt".into()),
            size_bytes: 10,
            kind: FileKind::Document,
            recoverability: Recoverability::Good,
            source_offset: Some(2),
            deleted: true,
            preview_available: true,
            extents: vec![FileExtent {
                offset_bytes: 2,
                length_bytes: 10,
                sparse: false,
            }],
            inline_data: None,
        };
        context
            .sessions
            .lock()
            .unwrap()
            .insert(ScanSession {
                scan_id: "scan-test".into(),
                device,
                reader_path: image_path.to_string_lossy().to_string(),
                reader_size: 16,
                files: vec![file],
            });

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "preview".into(),
                method: "recovery.preview".into(),
                params: json!({"scanId": "scan-test", "fileId": "f000000"}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["result"]["name"], "hello.txt");
        assert_eq!(value["result"]["mimeType"], "text/plain");
        assert_eq!(value["result"]["truncated"], false);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(value["result"]["dataBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(&decoded, b"23456789AB");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mime_types_are_derived_without_fabrication() {
        assert_eq!(mime_type_for("a.PNG", FileKind::Image), "image/png");
        assert_eq!(mime_type_for("a.pdf", FileKind::Document), "application/pdf");
        assert_eq!(mime_type_for("weird", FileKind::Unknown), "application/octet-stream");
    }

    struct FixtureDeviceManager {
        device: Device,
    }

    impl DeviceManager for FixtureDeviceManager {
        fn platform(&self) -> Platform {
            Platform::current()
        }

        fn list_devices(&self) -> Result<Vec<Device>> {
            Ok(vec![self.device.clone()])
        }
    }

    fn fixture_device(path: &std::path::Path, size: u64) -> Device {
        Device {
            id: "test:disk:fixture".into(),
            name: "fixture.img".into(),
            path: path.to_string_lossy().to_string(),
            kind: recoverx_core::device::DeviceKind::Disk,
            bus: "test".into(),
            vendor: None,
            model: Some("Disposable fixture".into()),
            serial: None,
            size_bytes: size,
            logical_sector_size: Some(512),
            physical_sector_size: Some(512),
            removable: true,
            read_only: false,
            system_disk: false,
            filesystem: None,
            mount_points: Vec::new(),
            access: recoverx_core::device::AccessState::readable(),
            partitions: Vec::new(),
        }
    }

    fn png_payload() -> Vec<u8> {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend_from_slice(&[0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0, 0, 0, 0]);
        png
    }

    async fn wait_terminal_event(
        rx: &mut mpsc::UnboundedReceiver<String>,
        event_type: &str,
    ) -> Value {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let line = match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Some(line)) => line,
                Ok(None) => panic!("event channel closed before {event_type}"),
                Err(_) => panic!("timed out waiting for {event_type}"),
            };
            let value: Value = serde_json::from_str(&line).unwrap();
            let event = value.get("event").cloned().unwrap_or(Value::Null);
            match event.get("type").and_then(Value::as_str) {
                Some("operation.failed") => panic!("operation failed unexpectedly: {event}"),
                Some(kind) if kind == event_type => return event.get("payload").cloned().unwrap_or(Value::Null),
                _ => continue,
            }
        }
    }

    #[tokio::test]
    async fn opened_disk_image_scans_previews_and_exports() {
        let dir = std::env::temp_dir().join(format!(
            "recoverx-engine-image-open-{}-{}",
            std::process::id(),
            next_operation_id("test")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("fixture.img");
        let png = png_payload();
        let mut image = vec![0u8; 4096];
        image.extend_from_slice(&png);
        image.extend_from_slice(&[0u8; 2048]);
        std::fs::write(&source, &image).unwrap();

        let (context, mut rx) = test_context_with_sink();

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "open".into(),
                method: "images.open".into(),
                params: json!({"path": source.to_string_lossy()}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(value.get("error").is_none(), "images.open failed: {value}");
        assert_eq!(value["result"]["bus"], "image");
        assert_eq!(value["result"]["readOnly"], true);
        let device_id = value["result"]["id"].as_str().unwrap().to_string();

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "list".into(),
                method: "devices.list".into(),
                params: json!({}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(
            value["result"]["devices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|device| device["id"] == device_id),
            "opened image missing from devices.list"
        );

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "get".into(),
                method: "devices.get".into(),
                params: json!({"id": device_id}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["result"]["id"], device_id);

        // Reject directories and missing paths instead of inventing a device.
        for bad in [dir.to_string_lossy().to_string(), dir.join("missing.img").to_string_lossy().to_string()] {
            let response = handle_request(
                Arc::clone(&context),
                EngineRequest {
                    id: "bad".into(),
                    method: "images.open".into(),
                    params: json!({"path": bad}),
                },
            )
            .await;
            let value = serde_json::to_value(response).unwrap();
            assert_eq!(value["error"]["code"], "INVALID_ARGUMENT");
        }

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "scan".into(),
                method: "scan.start".into(),
                params: json!({
                    "deviceId": device_id,
                    "mode": "signature",
                    "carvingMode": "validated",
                    "maxFileSizeBytes": 1048576
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(value.get("error").is_none(), "scan.start failed: {value}");
        let operation_id = value["result"]["operationId"].as_str().unwrap().to_string();
        context.release_response_gates();
        let scan_payload = wait_terminal_event(&mut rx, "scan.completed").await;
        let scan_result = serde_json::from_value::<ScanResult>(scan_payload).unwrap();
        assert_eq!(scan_result.scan_id, operation_id);
        assert_eq!(scan_result.files.len(), 1);
        let file = scan_result.files[0].clone();
        assert_eq!(file.name, "carved_00001000.png");

        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "preview".into(),
                method: "recovery.preview".into(),
                params: json!({"scanId": scan_result.scan_id, "fileId": file.id}),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        let preview_bytes = base64::engine::general_purpose::STANDARD
            .decode(value["result"]["dataBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(preview_bytes, png);

        let dest = dir.join("recovered");
        std::fs::create_dir_all(&dest).unwrap();
        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "export".into(),
                method: "recovery.export".into(),
                params: json!({
                    "scanId": scan_result.scan_id,
                    "fileIds": [file.id],
                    "destination": dest.to_string_lossy()
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(value.get("error").is_none(), "export start failed: {value}");
        context.release_response_gates();
        let report_payload = wait_terminal_event(&mut rx, "recovery.completed").await;
        let report: recoverx_core::modules::recovery_exporter::RecoveryReport =
            serde_json::from_value(report_payload).unwrap();
        assert_eq!(report.recovered, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(std::fs::read(&report.items[0].destination).unwrap(), png);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn signature_scan_preview_export_and_imaging_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "recoverx-engine-e2e-{}-{}",
            std::process::id(),
            next_operation_id("test")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("fixture.img");
        let png = png_payload();
        let mut image = vec![0u8; 4096];
        image.extend_from_slice(&png);
        image.extend_from_slice(&[0u8; 2048]);
        std::fs::write(&source, &image).unwrap();

        let manager: Arc<dyn DeviceManager> = Arc::new(FixtureDeviceManager {
            device: fixture_device(&source, image.len() as u64),
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        let context = Arc::new(ServerContext::new(
            manager,
            EngineInfo::current(false),
            StdoutSink { tx },
        ));

        // 1. Signature scan.
        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "scan".into(),
                method: "scan.start".into(),
                params: json!({
                    "deviceId": "test:disk:fixture",
                    "mode": "signature",
                    "carvingMode": "validated",
                    "maxFileSizeBytes": 1048576
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        let scan_operation = value["result"]["operationId"].as_str().unwrap().to_string();
        context.release_response_gates();
        let scan_payload = wait_terminal_event(&mut rx, "scan.completed").await;
        let scan_result = serde_json::from_value::<ScanResult>(scan_payload).unwrap();
        assert_eq!(scan_result.scan_id, scan_operation);
        assert!(!scan_result.cancelled);
        assert_eq!(scan_result.files.len(), 1);
        let file = scan_result.files[0].clone();
        assert_eq!(file.name, "carved_00001000.png");
        assert_eq!(file.size_bytes, png.len() as u64);

        // 2. Preview real bytes.
        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "preview".into(),
                method: "recovery.preview".into(),
                params: json!({
                    "scanId": scan_result.scan_id,
                    "fileId": file.id,
                    "maxBytes": 4096
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(
            value.get("error").is_none(),
            "preview failed: {value}"
        );
        let preview_bytes = base64::engine::general_purpose::STANDARD
            .decode(value["result"]["dataBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(preview_bytes, png);
        assert_eq!(value["result"]["mimeType"], "image/png");
        assert_eq!(value["result"]["truncated"], false);

        // 3. Export with verification.
        let dest = dir.join("recovered");
        std::fs::create_dir_all(&dest).unwrap();
        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "export".into(),
                method: "recovery.export".into(),
                params: json!({
                    "scanId": scan_result.scan_id,
                    "fileIds": [file.id],
                    "destination": dest.to_string_lossy(),
                    "preserveDirectoryStructure": true,
                    "overwriteExisting": false
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(value.get("error").is_none(), "export start failed: {value}");
        context.release_response_gates();
        let report_payload = wait_terminal_event(&mut rx, "recovery.completed").await;
        let report: recoverx_core::modules::recovery_exporter::RecoveryReport =
            serde_json::from_value(report_payload).unwrap();
        assert_eq!(report.requested, 1);
        assert_eq!(report.recovered, 1);
        assert_eq!(report.failed, 0);
        assert!(report.items[0].success);
        assert!(report.items[0].verified_sha256.is_some());
        let exported = std::fs::read(&report.items[0].destination).unwrap();
        assert_eq!(exported, png);

        // 4. Imaging with verification.
        let image_target = dir.join("disk-image.bin");
        let response = handle_request(
            Arc::clone(&context),
            EngineRequest {
                id: "image".into(),
                method: "imaging.start".into(),
                params: json!({
                    "deviceId": "test:disk:fixture",
                    "destination": image_target.to_string_lossy(),
                    "blockSize": 512,
                    "verifyAfterWrite": true
                }),
            },
        )
        .await;
        let value = serde_json::to_value(response).unwrap();
        assert!(value.get("error").is_none(), "imaging start failed: {value}");
        context.release_response_gates();
        let image_payload = wait_terminal_event(&mut rx, "imaging.completed").await;
        let report: recoverx_core::modules::disk_imager::ImageReport =
            serde_json::from_value(image_payload).unwrap();
        assert!(report.verified);
        assert!(!report.cancelled);
        assert_eq!(report.bytes_written, image.len() as u64);
        assert_eq!(std::fs::read(&image_target).unwrap(), image);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn smart_report_serializes_with_camel_case() {
        let report = SmartReport {
            device_id: "d".into(),
            health: SmartHealth::Unknown,
            temperature_celsius: Some(35),
            power_on_hours: None,
            attributes: Vec::new(),
            note: Some("test".into()),
        };
        let value = serde_json::to_value(report).unwrap();
        assert_eq!(value["temperatureCelsius"], 35);
        assert_eq!(value["health"], "unknown");
    }
}
