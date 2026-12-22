use crate::error::{RecoverxError, Result};

/// Read-only random access to a device, volume or disposable image.
///
/// By design this trait exposes no write, format, repair or ioctl method.
/// Platform implementations open sources with read-only handles and map
/// disconnect/read failures into structured errors instead of panicking.
pub trait BlockReader: Send {
    fn device_id(&self) -> &str;
    fn device_path(&self) -> &str;
    fn size_bytes(&self) -> u64;

    /// Always true for source block readers. Image readers may also report true.
    fn is_read_only(&self) -> bool {
        true
    }

    /// Read up to `buf.len()` bytes at `offset`, returning the number of bytes
    /// read (0 at EOF). Implementations retry on EINTR and tolerate short reads.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize>;

    /// Fill `buf` completely or fail with a structured error.
    fn read_exact_at(&mut self, mut offset: u64, mut buf: &mut [u8]) -> Result<()> {
        while !buf.is_empty() {
            let read = self.read_at(offset, buf)?;
            if read == 0 {
                return Err(RecoverxError::io(
                    format!("unexpected end of device at offset {offset}"),
                    std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "end of device"),
                ));
            }
            offset = offset.saturating_add(read as u64);
            buf = &mut buf[read..];
        }
        Ok(())
    }
}

/// Opens a source device read-only. Implementations must reject writes.
pub trait BlockReaderProvider {
    fn open_read_only(&self, device_id: &str, path: &str, size_bytes: u64) -> Result<Box<dyn BlockReader>>;
}
