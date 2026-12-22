# Safety Model

RecoverX is designed around one rule: **a source drive is evidence and must never be modified.**

## Enforced read-only source access

- **Linux** — `LinuxBlockReader` opens block device paths with `OpenOptions::read(true)` only (`O_RDONLY`). Reads use positioned `pread` (`FileExt::read_at`) so file offsets are not mutated. No write syscall path exists.
- **Windows** — `WindowsBlockReader` calls `CreateFileW` with `GENERIC_READ` only and `FILE_SHARE_READ | FILE_SHARE_WRITE` (sharing flags do not grant write access). Reads use `FileExt::seek_read`. No write/format/repair IOCTL is issued; the only IOCTLs used are read-only queries (`IOCTL_STORAGE_GET_DEVICE_NUMBER`, `IOCTL_DISK_GET_LENGTH_INFO`, `IOCTL_DISK_GET_DRIVE_GEOMETRY`, `IOCTL_STORAGE_QUERY_PROPERTY`, `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, `IOCTL_STORAGE_PREDICT_FAILURE` for SMART failure prediction). Windows code is compile-checked only so far.
- **No repair or format** — RecoverX does not run `chkdsk`, `fsck`, `mkfs`, `diskpart`, `format`, TRIM/discard, or any repair command. It never mounts or locks volumes.
- **No write path to a source device** — The only writes in the project target user-selected destinations that have passed safety validation:
  - the destination probe file used to verify a recovery folder is writable;
  - exported recovered files (temporary file, hash verification, final rename);
  - disk image output (`.partial`, `.badblocks.txt`, final rename);
  - the engine's own stdout protocol responses.
- **SMART is read-only** — On Linux RecoverX only invokes `smartctl -j -a` (query). It never runs short/long self-tests, abort tests, or firmware operations. On Windows only read-only IOCTLs are used.

## Destination validation

Implemented in `native/crates/recoverx-core/src/safety.rs` (`validate_destination`) and enforced by the engine:

1. Rejects an empty path.
2. Requires the destination to exist and be a directory; resolves symlinks via `canonicalize`.
3. Rejects the destination if it equals the source device path.
4. Collects mount points from the device and all its partitions (`Device::all_mount_points()`); rejects the destination if it is equal to or beneath any canonicalized source mount point.
5. Creates and immediately removes a uniquely named `.recoverx-write-test-<pid>-<nonce>` probe file to verify real writability, mapping permission errors to `PERMISSION_DENIED`.

Because the check is conservative, a source disk that hosts `/` (the system disk) causes **no local directory** to be accepted as a destination. Recovering from or imaging the system disk requires writing to another physical drive or removable destination; the UI surfaces the `DESTINATION_REJECTED` error instead of weakening the check.

Opened disk images (`images.open` / **Open disk image**) are regular files that are canonicalized, probed and opened read-only. RecoverX never mounts them; they are exposed as `bus: "image"` devices with `systemDisk: false` and no mount points, so destination safety still rejects writing into the image file path itself while allowing a separate output folder.

Additional rules:

- **Export** — preserves relative directory structure by default, sanitizes path components, writes each file to a temporary name, re-reads it and verifies SHA-256 before renaming; refuses to overwrite existing files unless `overwriteExisting` is set; reports per-file success/failure with no fabricated success.
- **Imaging** — validates the parent directory with `validate_destination`, rejects source device/partition paths, rejects any existing destination file (never overwrites), writes to `<destination>.partial`, zero-fills and records unreadable blocks in `<destination>.badblocks.txt`, verifies the full SHA-256 when requested, and renames only on success.
- **Preview** — re-opens the source read-only from the in-engine scan session; the renderer cannot supply arbitrary offsets or paths.

Tests cover acceptance of a separate writable directory outside source mounts, rejection of a destination inside a source mount, rejection of missing destinations, rejection of non-directory destinations, and end-to-end export/imaging against disposable image fixtures.

## SSD, TRIM and overwrite warnings

- **TRIM/discard** on SSDs can erase deleted blocks in the background, sometimes within seconds. Deleted files on SSDs are often unrecoverable regardless of software.
- **Overwrites** permanently destroy old sector contents. Continued use of a drive after data loss risks overwriting recoverable data.
- **Failing drives** should be imaged before scanning. Disk Imaging is implemented; once an image is created, scan the image instead of stressing the original hardware. In the meantime, do not write to a failing drive.
- **Encryption and damaged media** can likewise prevent recovery; RecoverX reports what the read-only source actually contains.
- These warnings are shown in the dashboard, recovery guide, source selector, and documentation. RecoverX never fabricates recoverable files, fake progress, or claims success when data is gone.

## Error handling and disconnects

- Device access failures map to structured states (`readable`, `permission_denied`, `device_not_ready`, `device_not_found`) with human-readable messages; discovery never crashes when a single device fails.
- Missing elevation is shown as a warning banner, not an empty/fake device list.
- Read errors map to `DEVICE_DISCONNECTED` or `IO_ERROR` with `recoverable` flags. Pending requests are rejected cleanly on engine crash or timeout; the engine can be restarted from the UI.
- Background operation failures arrive as `operation.failed` with structured errors; malformed events are ignored by the renderer.
- Imaging tolerates unreadable source blocks: they are zero-filled and recorded in the bad-block map rather than silently dropped.

## Disposable media and test data

- Rust unit tests use synthetic sysfs/procfs fixtures in temporary directories; they do not open host block devices.
- Safety tests use temporary directories only.
- Recovery integration tests build disposable filesystem images in temp directories (`mkfs.ext4`/`debugfs`, `mkfs.ntfs`/`ntfscp`, `mkfs.vfat`, synthetic exFAT) and exercise scan/preview/export/imaging on those image files. Malformed, zero-length and truncated images are verified to fail cleanly.
- Do not test write or destructive operations on real drives. When manually validating, use a loopback file image (`truncate -s 64M test.img`, `losetup`) or a dedicated throwaway USB drive with no valuable data.
- The engine protocol test calls read-only discovery on the host only; it requires no elevation and never writes to devices.
- SMART tests use parser fixtures (ATA/NVMe/error/permission-denied/failing) and do not require live SMART access.

## Privilege model

Elevation is required only to open raw devices read-only:

- Linux: root or udev rule granting read access. Run `sudo npm run dev` only for development builds in a trusted environment. Linux SMART queries may also need elevation depending on the drive/device permissions.
- Windows: Administrator token. Standard users can still enumerate devices and see honest access states.

Elevation does not unlock or enable any writing or repair operations to sources — none exist.

## Reporting and privacy

The engine is a local child process communicating over stdio. RecoverX does not include telemetry, analytics, update pings, or cloud upload of device data. Diagnostic messages stay local in stderr/console. On Linux, SMART queries invoke the locally installed `smartctl` binary with the device path; no network access is involved.
