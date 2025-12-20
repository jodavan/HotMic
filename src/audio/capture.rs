use super::level::calculate_rms_db;
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    DEVICE_STATE_ACTIVE, WAVEFORMATEX,
};
use windows::Win32::System::Com::STGM;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// Audio capture state
pub struct AudioCapture {
    client: IAudioClient,
    capture_client: IAudioCaptureClient,
    format: *const WAVEFORMATEX,
    is_capturing: AtomicBool,
    current_level_db: Arc<Mutex<f32>>,
}

// Safety: AudioCapture manages COM objects that are thread-safe
unsafe impl Send for AudioCapture {}
unsafe impl Sync for AudioCapture {}

impl AudioCapture {
    /// Create audio capture for the default recording device
    pub fn new_default() -> Result<Self> {
        Self::new(None)
    }

    /// Create audio capture for a specific device (None = default)
    pub fn new(device_id: Option<&str>) -> Result<Self> {
        unsafe {
            // Initialize COM
            CoInitializeEx(None, COINIT_MULTITHREADED).ok();

            // Get device enumerator
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .context("Failed to create device enumerator")?;

            // Get device
            let device = if let Some(id) = device_id {
                let wide_id: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
                enumerator
                    .GetDevice(PCWSTR(wide_id.as_ptr()))
                    .context("Failed to get specified audio device")?
            } else {
                enumerator
                    .GetDefaultAudioEndpoint(eCapture, eConsole)
                    .context("Failed to get default audio device")?
            };

            // Activate audio client
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .context("Failed to activate audio client")?;

            // Get mix format
            let format = client.GetMixFormat().context("Failed to get mix format")?;

            // Initialize in shared mode
            // Use 100ms buffer (100 * 10000 = 1,000,000 100-ns units)
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    0, // No special flags for capture
                    1_000_000,
                    0,
                    format,
                    None,
                )
                .context("Failed to initialize audio client")?;

            // Get capture client
            let capture_client: IAudioCaptureClient = client
                .GetService()
                .context("Failed to get capture client")?;

            Ok(Self {
                client,
                capture_client,
                format,
                is_capturing: AtomicBool::new(false),
                current_level_db: Arc::new(Mutex::new(f32::NEG_INFINITY)),
            })
        }
    }

    /// Start capturing audio
    pub fn start(&self) -> Result<()> {
        if self.is_capturing.load(Ordering::SeqCst) {
            return Ok(());
        }

        unsafe {
            self.client.Start().context("Failed to start capture")?;
        }
        self.is_capturing.store(true, Ordering::SeqCst);
        log::debug!("Audio capture started");
        Ok(())
    }

    /// Stop capturing audio
    pub fn stop(&self) -> Result<()> {
        if !self.is_capturing.load(Ordering::SeqCst) {
            return Ok(());
        }

        unsafe {
            self.client.Stop().context("Failed to stop capture")?;
        }
        self.is_capturing.store(false, Ordering::SeqCst);
        log::debug!("Audio capture stopped");
        Ok(())
    }

    /// Read and process available audio data, returns current level in dB
    pub fn read_level(&self) -> Result<f32> {
        if !self.is_capturing.load(Ordering::SeqCst) {
            return Ok(f32::NEG_INFINITY);
        }

        unsafe {
            let format = &*self.format;
            let channels = format.nChannels as usize;

            let mut total_samples: Vec<f32> = Vec::new();

            // Read all available packets
            loop {
                let packet_length = match self.capture_client.GetNextPacketSize() {
                    Ok(len) => len,
                    Err(_) => break,
                };

                if packet_length == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut frames_available = 0u32;
                let mut flags = 0u32;

                if self
                    .capture_client
                    .GetBuffer(
                        &mut data_ptr,
                        &mut frames_available,
                        &mut flags,
                        None,
                        None,
                    )
                    .is_err()
                {
                    break;
                }

                // Check if buffer is silent
                if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 {
                    let _ = self.capture_client.ReleaseBuffer(frames_available);
                    continue;
                }

                // Convert samples to f32
                let sample_count = frames_available as usize * channels;

                // Handle different sample formats
                if format.wBitsPerSample == 32 {
                    // 32-bit float
                    let samples = std::slice::from_raw_parts(data_ptr as *const f32, sample_count);
                    total_samples.extend_from_slice(samples);
                } else if format.wBitsPerSample == 16 {
                    // 16-bit PCM
                    let samples = std::slice::from_raw_parts(data_ptr as *const i16, sample_count);
                    for s in samples {
                        total_samples.push(*s as f32 / 32768.0);
                    }
                }

                let _ = self.capture_client.ReleaseBuffer(frames_available);
            }

            let level_db = if total_samples.is_empty() {
                f32::NEG_INFINITY
            } else {
                calculate_rms_db(&total_samples)
            };

            *self.current_level_db.lock().unwrap() = level_db;
            Ok(level_db)
        }
    }

    /// Get the last read level without reading new data
    pub fn get_current_level(&self) -> f32 {
        *self.current_level_db.lock().unwrap()
    }

    /// Check if currently capturing
    pub fn is_capturing(&self) -> bool {
        self.is_capturing.load(Ordering::SeqCst)
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// List available audio capture devices
/// Returns Vec of (friendly_name, device_id)
pub fn list_capture_devices() -> Result<Vec<(String, String)>> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok();

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

        let collection = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;

        let count = collection.GetCount()?;
        let mut devices = Vec::new();

        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                // Get device ID
                let id = device.GetId()
                    .ok()
                    .and_then(|pwstr| pwstr.to_string().ok())
                    .unwrap_or_default();

                // Get friendly name from property store
                // STGM_READ = 0
                let name = device.OpenPropertyStore(STGM(0))
                    .ok()
                    .and_then(|props| props.GetValue(&PKEY_Device_FriendlyName).ok())
                    .and_then(|val| {
                        // Use the PROPVARIANT's to_string if available, otherwise try raw access
                        // In windows 0.58, PROPVARIANT for strings uses pwszVal
                        use windows::core::PWSTR;
                        let vt = val.as_raw().Anonymous.Anonymous.vt;
                        if vt == 31 { // VT_LPWSTR
                            let pwstr_ptr = val.as_raw().Anonymous.Anonymous.Anonymous.pwszVal;
                            if !pwstr_ptr.is_null() {
                                let pwstr = PWSTR(pwstr_ptr);
                                return pwstr.to_string().ok();
                            }
                        }
                        None
                    })
                    .unwrap_or_else(|| id.clone());

                if !id.is_empty() {
                    devices.push((name, id));
                }
            }
        }

        Ok(devices)
    }
}
