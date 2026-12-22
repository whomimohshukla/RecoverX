//! Native engine module boundaries. Each file defines the typed contract for
//! one stage of the recovery pipeline. Platform specifics are injected behind
//! these traits so Windows and Linux share the same workflows.

pub mod block_reader;
pub mod deep_scanner;
pub mod device_manager;
pub mod disk_imager;
pub mod filesystem_detector;
pub mod partition_scanner;
pub mod quick_scanner;
pub mod recovery_exporter;
pub mod signature_scanner;
pub mod smart_monitor;
