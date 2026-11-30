use super::level::calculate_rms_db;
use anyhow::{bail, Context, Result};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM,
};

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

/// Sample layouts the level meter can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFormat {
    F32,
    I16,
    I32,
}

impl SampleFormat {
    /// Map a mix format to a readable layout. Anything else is an error, because reading it
    /// as nothing would look like a muted microphone.
    fn from_wave_format(tag: u16, bits: u16, sub_format: Option<GUID>) -> Result<Self> {
        let is_float = match (tag, sub_format) {
            (WAVE_FORMAT_IEEE_FLOAT, _) => true,
            (WAVE_FORMAT_PCM, _) => false,
            (WAVE_FORMAT_EXTENSIBLE, Some(sub)) if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => true,
            (WAVE_FORMAT_EXTENSIBLE, Some(sub)) if sub == KSDATAFORMAT_SUBTYPE_PCM => false,
            _ => bail!("Unsupported audio format (tag {tag:#06x}, sub-format {sub_format:?})"),
        };
        match (is_float, bits) {
            (true, 32) => Ok(Self::F32),
            (false, 16) => Ok(Self::I16),
            (false, 32) => Ok(Self::I32),
            _ => bail!("Unsupported audio format ({} {bits}-bit)", if is_float { "float" } else { "PCM" }),
        }
    }
}

thread_local! {
    static COM_READY: Cell<bool> = const { Cell::new(false) };
}

/// Initialize COM once per thread. A thread already in a single-threaded apartment
/// (the settings window's) can use COM as it is.
fn ensure_com() -> Result<()> {
    if COM_READY.get() {
        return Ok(());
    }
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() && hr != RPC_E_CHANGED_MODE {
        return Err(windows::core::Error::from(hr)).context("Failed to initialize COM");
    }
    COM_READY.set(true);
    Ok(())
}

/// Audio capture state. Used only on the thread that created it.
pub struct AudioCapture {
    client: IAudioClient,
    capture_client: IAudioCaptureClient,
    channels: usize,
    sample_format: SampleFormat,
    is_capturing: AtomicBool,
}

impl AudioCapture {
    /// Create audio capture for a specific device (None = default)
    pub fn new(device_id: Option<&str>) -> Result<Self> {
        ensure_com()?;
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .context("Failed to create device enumerator")?;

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

            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .context("Failed to activate audio client")?;

            let format = client.GetMixFormat().context("Failed to get mix format")?;
            let opened = Self::open(&client, format);
            CoTaskMemFree(Some(format as *const _));
            let (channels, sample_format) = opened?;

            let capture_client: IAudioCaptureClient = client
                .GetService()
                .context("Failed to get capture client")?;

            Ok(Self {
                client,
                capture_client,
                channels,
                sample_format,
                is_capturing: AtomicBool::new(false),
            })
        }
    }

    /// Check the mix format and initialize the client in shared mode with it.
    unsafe fn open(client: &IAudioClient, format: *const WAVEFORMATEX) -> Result<(usize, SampleFormat)> {
        let wave = &*format;
        let sub_format = (wave.wFormatTag == WAVE_FORMAT_EXTENSIBLE && wave.cbSize >= 22)
            .then(|| std::ptr::addr_of!((*(format as *const WAVEFORMATEXTENSIBLE)).SubFormat).read_unaligned());
        let sample_format = SampleFormat::from_wave_format(wave.wFormatTag, wave.wBitsPerSample, sub_format)?;

        // Use 100ms buffer (100 * 10000 = 1,000,000 100-ns units)
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, format, None)
            .context("Failed to initialize audio client")?;
        Ok((wave.nChannels as usize, sample_format))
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

    /// Read the audio captured since the last call and return its level in dB, or `None`
    /// when no new audio has arrived. A device error is returned as an error, never as silence.
    pub fn read_level(&self) -> Result<Option<f32>> {
        if !self.is_capturing.load(Ordering::SeqCst) {
            return Ok(None);
        }

        let mut samples: Vec<f32> = Vec::new();
        unsafe {
            loop {
                let packet_length = self
                    .capture_client
                    .GetNextPacketSize()
                    .context("Failed to read capture packet size")?;
                if packet_length == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut frames_available = 0u32;
                let mut flags = 0u32;
                self.capture_client
                    .GetBuffer(&mut data_ptr, &mut frames_available, &mut flags, None, None)
                    .context("Failed to get capture buffer")?;

                let sample_count = frames_available as usize * self.channels;
                if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 {
                    // The device reports this packet as silence; it counts as silence.
                    samples.resize(samples.len() + sample_count, 0.0);
                } else {
                    match self.sample_format {
                        SampleFormat::F32 => {
                            samples.extend_from_slice(std::slice::from_raw_parts(data_ptr as *const f32, sample_count));
                        }
                        SampleFormat::I16 => samples.extend(
                            std::slice::from_raw_parts(data_ptr as *const i16, sample_count)
                                .iter()
                                .map(|s| *s as f32 / 32768.0),
                        ),
                        SampleFormat::I32 => samples.extend(
                            std::slice::from_raw_parts(data_ptr as *const i32, sample_count)
                                .iter()
                                .map(|s| *s as f32 / 2_147_483_648.0),
                        ),
                    }
                }

                self.capture_client
                    .ReleaseBuffer(frames_available)
                    .context("Failed to release capture buffer")?;
            }
        }

        if samples.is_empty() {
            return Ok(None);
        }
        Ok(Some(calculate_rms_db(&samples)))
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
    ensure_com()?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

        let collection = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;

        let count = collection.GetCount()?;
        let mut devices = Vec::new();

        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                // GetId allocates the string with CoTaskMemAlloc
                let id = match device.GetId() {
                    Ok(pwstr) => {
                        let id = pwstr.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pwstr.0 as *const _));
                        id
                    }
                    Err(_) => String::new(),
                };

                // Get friendly name from property store
                // STGM_READ = 0
                let name = device.OpenPropertyStore(STGM(0))
                    .ok()
                    .and_then(|props| props.GetValue(&PKEY_Device_FriendlyName).ok())
                    .and_then(|val| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_formats() {
        assert_eq!(SampleFormat::from_wave_format(WAVE_FORMAT_IEEE_FLOAT, 32, None).unwrap(), SampleFormat::F32);
        assert_eq!(SampleFormat::from_wave_format(WAVE_FORMAT_PCM, 16, None).unwrap(), SampleFormat::I16);
        assert_eq!(
            SampleFormat::from_wave_format(WAVE_FORMAT_EXTENSIBLE, 32, Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT)).unwrap(),
            SampleFormat::F32
        );
        assert_eq!(
            SampleFormat::from_wave_format(WAVE_FORMAT_EXTENSIBLE, 32, Some(KSDATAFORMAT_SUBTYPE_PCM)).unwrap(),
            SampleFormat::I32
        );
    }

    #[test]
    fn unsupported_formats_are_errors() {
        assert!(SampleFormat::from_wave_format(WAVE_FORMAT_PCM, 24, None).is_err());
        assert!(SampleFormat::from_wave_format(WAVE_FORMAT_PCM, 8, None).is_err());
        assert!(SampleFormat::from_wave_format(WAVE_FORMAT_IEEE_FLOAT, 64, None).is_err());
        assert!(SampleFormat::from_wave_format(WAVE_FORMAT_EXTENSIBLE, 32, None).is_err());
        assert!(SampleFormat::from_wave_format(0x0055, 16, None).is_err());
    }
}
