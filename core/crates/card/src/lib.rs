//! The NVIDIA card as Daimo's networks on candle share it: the device, the context a thread needs before it drops a
//! tensor, and the memory given back to the driver.

use candle_core::Device;

/// The processor, or the first card when the build has CUDA.
pub fn device(cuda: bool) -> Result<Device, String> {
    if cuda {
        Device::new_cuda(0).map_err(|e| format!("cuda: {e}"))
    } else {
        Ok(Device::Cpu)
    }
}

/// The card memory freed by dropped tensors back to the driver: candle allocates from CUDA's pool
/// (cuMemAllocAsync), which keeps what is freed for itself until it is trimmed.
pub fn give_back(device: &Device) -> Result<(), String> {
    #[cfg(feature = "cuda")]
    if let Ok(cuda) = device.as_cuda_device() {
        let stream = cuda.cuda_stream();
        stream.synchronize().map_err(|e| format!("cuda: {e:?}"))?;
        let dev = stream.context().cu_device();
        // SAFETY: the device is the stream's own, and its default pool lives as long as the context
        unsafe {
            let pool = candle_core::cuda_backend::cudarc::driver::result::device::get_default_mem_pool(dev)
                .map_err(|e| format!("cuda: {e:?}"))?;
            candle_core::cuda_backend::cudarc::driver::result::mem_pool::trim_to(pool, 0)
                .map_err(|e| format!("cuda: {e:?}"))?;
        }
    }
    let _ = device;
    Ok(())
}

/// The card's context on this thread. A tensor dropped on a thread without it (the scheduler's, which lets blocks go)
/// is not freed, and cudarc fails its next call with that error.
pub fn bind(device: &Device) -> Result<(), String> {
    #[cfg(feature = "cuda")]
    if let Ok(cuda) = device.as_cuda_device() {
        cuda.cuda_stream().context().bind_to_thread().map_err(|e| format!("cuda: {e:?}"))?;
    }
    let _ = device;
    Ok(())
}

/// The last field of what holds tensors on the card: fields drop in order, so the memory goes back once they are gone.
pub struct GiveBack(pub Device);

impl Drop for GiveBack {
    fn drop(&mut self) {
        let _ = give_back(&self.0);
    }
}
