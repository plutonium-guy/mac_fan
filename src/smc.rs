// AppleSMC IOKit user-client wrapper for fan + temperature access on macOS.
//
// Reading SMC keys works without elevated privileges.
// Writing fan keys (F<n>Md, F<n>Tg, ...) requires root.
//
// Reverse-engineered structures and selectors are based on:
//   https://github.com/hholtmann/smcFanControl
//   https://github.com/beltex/SMCKit

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use anyhow::{Result, anyhow, bail};
use std::ffi::CString;
use std::mem::{size_of, zeroed};
use std::os::raw::{c_char, c_int, c_void};

#[cfg(target_os = "macos")]
use mach2::kern_return::KERN_SUCCESS;
#[cfg(target_os = "macos")]
use mach2::port::MACH_PORT_NULL;
#[cfg(target_os = "macos")]
use mach2::traps::mach_task_self;

#[cfg(target_os = "macos")]
type mach_port_t = u32;
#[cfg(target_os = "macos")]
type io_object_t = u32;
#[cfg(target_os = "macos")]
type io_iterator_t = io_object_t;
#[cfg(target_os = "macos")]
type io_service_t = io_object_t;
#[cfg(target_os = "macos")]
type io_connect_t = io_object_t;
#[cfg(target_os = "macos")]
type kern_return_t = c_int;
#[cfg(target_os = "macos")]
type CFMutableDictionaryRef = *mut c_void;
#[cfg(target_os = "macos")]
type CFDictionaryRef = *const c_void;

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(
        mainPort: mach_port_t,
        matching: CFDictionaryRef,
        iterator: *mut io_iterator_t,
    ) -> kern_return_t;
    fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    fn IOServiceOpen(
        service: io_service_t,
        owning_task: mach_port_t,
        connect_type: u32,
        connection: *mut io_connect_t,
    ) -> kern_return_t;
    fn IOServiceClose(conn: io_connect_t) -> kern_return_t;
    fn IOObjectRelease(obj: io_object_t) -> kern_return_t;
    fn IOConnectCallStructMethod(
        conn: io_connect_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SMCKeyDataVers {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SMCKeyDataPLimit {
    version: u16,
    length: u16,
    cpu_plimit: u32,
    gpu_plimit: u32,
    mem_plimit: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SMCKeyDataKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SMCKeyData {
    key: u32,
    vers: SMCKeyDataVers,
    plimit: SMCKeyDataPLimit,
    key_info: SMCKeyDataKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const KERNEL_INDEX_SMC: u32 = 2;
const SMC_CMD_READ_BYTES: u8 = 5;
const SMC_CMD_WRITE_BYTES: u8 = 6;
const SMC_CMD_READ_INDEX: u8 = 8;
const SMC_CMD_READ_KEYINFO: u8 = 9;

/// Public re-export of the decoder for use by the offline `decode` subcommand.
pub fn decode_numeric_public(dtype: u32, bytes: &[u8]) -> Option<f32> {
    decode_numeric(dtype, bytes)
}

/// Parse "1f ab 7a 44" or "1fab7a44" into bytes.
pub fn parse_hex(s: &str) -> Result<Vec<u8>> {
    let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() % 2 != 0 {
        bail!("hex string must have even number of characters, got {}", cleaned.len());
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for chunk in cleaned.as_bytes().chunks(2) {
        let s = std::str::from_utf8(chunk).map_err(|e| anyhow!("bad utf-8 in hex: {e}"))?;
        let byte = u8::from_str_radix(s, 16).map_err(|e| anyhow!("invalid hex byte '{s}': {e}"))?;
        out.push(byte);
    }
    Ok(out)
}

/// Like `fourcc` but pads short type codes with spaces to four chars (so
/// users can type "flt" or "ui8" without the trailing space).
pub fn fourcc_padded(s: &str) -> Result<u32> {
    let padded = if s.len() < 4 {
        let mut p = s.to_string();
        while p.len() < 4 {
            p.push(' ');
        }
        p
    } else {
        s.to_string()
    };
    fourcc(&padded)
}

fn fourcc(s: &str) -> Result<u32> {
    let b = s.as_bytes();
    if b.len() != 4 {
        bail!("SMC key must be 4 bytes, got {:?}", s);
    }
    Ok(((b[0] as u32) << 24) | ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | (b[3] as u32))
}

fn decode_numeric(dtype: u32, bytes: &[u8]) -> Option<f32> {
    let t = fourcc_to_string(dtype);
    let t = t.trim();
    match t {
        "flt" if bytes.len() >= 4 => Some(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        "ioft" if bytes.len() >= 8 => {
            // ioft = IOKit fixed 64-bit, with 16 fractional bits.
            let v = i64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            Some(v as f32 / 65536.0)
        }
        "fpe2" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 4.0),
        "fp1f" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 32768.0),
        "fp4c" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 4096.0),
        "fp5b" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 2048.0),
        "fp6a" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 1024.0),
        "fp79" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 512.0),
        "fp88" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 256.0),
        "sp78" if bytes.len() >= 2 => Some(i16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 256.0),
        "sp87" if bytes.len() >= 2 => Some(i16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 128.0),
        "sp96" if bytes.len() >= 2 => Some(i16::from_be_bytes([bytes[0], bytes[1]]) as f32 / 64.0),
        "ui8" if !bytes.is_empty() => Some(bytes[0] as f32),
        "ui16" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32),
        "ui32" if bytes.len() >= 4 => Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32),
        "si8" if !bytes.is_empty() => Some(bytes[0] as i8 as f32),
        "si16" if bytes.len() >= 2 => Some(i16::from_be_bytes([bytes[0], bytes[1]]) as f32),
        _ => None,
    }
}

fn encode_numeric(dtype: u32, dsize: u32, val: f32) -> Option<Vec<u8>> {
    let t = fourcc_to_string(dtype);
    let t = t.trim();
    let n = dsize as usize;
    let mut buf = vec![0u8; n];
    match t {
        "flt" if n >= 4 => buf[..4].copy_from_slice(&val.to_le_bytes()),
        "fpe2" if n >= 2 => buf[..2]
            .copy_from_slice(&((val * 4.0).round().clamp(0.0, 65535.0) as u16).to_be_bytes()),
        "fp88" if n >= 2 => buf[..2]
            .copy_from_slice(&((val * 256.0).round().clamp(0.0, 65535.0) as u16).to_be_bytes()),
        "sp78" if n >= 2 => buf[..2]
            .copy_from_slice(&((val * 256.0).round().clamp(-32768.0, 32767.0) as i16).to_be_bytes()),
        "ui8" => buf[0] = val.round().clamp(0.0, 255.0) as u8,
        "ui16" if n >= 2 => buf[..2]
            .copy_from_slice(&(val.round().clamp(0.0, 65535.0) as u16).to_be_bytes()),
        "ui32" if n >= 4 => buf[..4]
            .copy_from_slice(&(val.round().clamp(0.0, u32::MAX as f32) as u32).to_be_bytes()),
        _ => return None,
    }
    Some(buf)
}

fn fourcc_to_string(v: u32) -> String {
    let b = [(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8];
    b.iter()
        .map(|&c| if (32..127).contains(&c) { c as char } else { '?' })
        .collect()
}

#[derive(Debug, Clone)]
pub struct FanInfo {
    pub index: u8,
    pub name: Option<String>,
    pub actual: Option<f32>,
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub target: Option<f32>,
    pub safe: Option<f32>,
    pub mode: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct TempReading {
    pub key: String,
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Default)]
pub struct PowerInfo {
    pub system_watts: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub gpu_watts: Option<f32>,
    pub battery_amperes: Option<f32>,
}

#[cfg(target_os = "macos")]
pub struct Smc {
    conn: io_connect_t,
}

#[cfg(target_os = "macos")]
impl Smc {
    pub fn open() -> Result<Self> {
        unsafe {
            let name = CString::new("AppleSMC").unwrap();
            let matching = IOServiceMatching(name.as_ptr());
            if matching.is_null() {
                bail!("IOServiceMatching(AppleSMC) returned null");
            }
            let mut iter: io_iterator_t = 0;
            let kr = IOServiceGetMatchingServices(
                MACH_PORT_NULL,
                matching as CFDictionaryRef,
                &mut iter,
            );
            if kr != KERN_SUCCESS {
                bail!("IOServiceGetMatchingServices failed kr=0x{:x}", kr);
            }
            let device = IOIteratorNext(iter);
            IOObjectRelease(iter);
            if device == 0 {
                bail!("AppleSMC service not found");
            }
            let mut conn: io_connect_t = 0;
            let kr = IOServiceOpen(device, mach_task_self(), 0, &mut conn);
            IOObjectRelease(device);
            if kr != KERN_SUCCESS {
                bail!("IOServiceOpen failed kr=0x{:x}", kr);
            }
            Ok(Smc { conn })
        }
    }

    fn call(&self, input: SMCKeyData) -> Result<SMCKeyData> {
        let mut output: SMCKeyData = unsafe { zeroed() };
        let mut out_size = size_of::<SMCKeyData>();
        let kr = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                KERNEL_INDEX_SMC,
                &input as *const _ as *const c_void,
                size_of::<SMCKeyData>(),
                &mut output as *mut _ as *mut c_void,
                &mut out_size,
            )
        };
        if kr != KERN_SUCCESS {
            let label = match kr as u32 {
                0xe00002c1 => " (root privileges required)",
                0xe00002c2 => " (operation not supported by this SMC)",
                0xe00002bc => " (no such SMC key)",
                _ => "",
            };
            bail!("IOConnectCallStructMethod kr=0x{:x}{}", kr as u32, label);
        }
        Ok(output)
    }

    pub fn key_info(&self, key: &str) -> Result<(u32, u32)> {
        let mut input: SMCKeyData = unsafe { zeroed() };
        input.key = fourcc(key)?;
        input.data8 = SMC_CMD_READ_KEYINFO;
        let out = self.call(input)?;
        if out.result != 0 {
            bail!("key_info {} failed result=0x{:x}", key, out.result);
        }
        let ki = out.key_info;
        Ok((ki.data_type, ki.data_size))
    }

    pub fn read_key(&self, key: &str) -> Result<(u32, Vec<u8>)> {
        let (dtype, dsize) = self.key_info(key)?;
        let mut input: SMCKeyData = unsafe { zeroed() };
        input.key = fourcc(key)?;
        input.key_info.data_size = dsize;
        input.data8 = SMC_CMD_READ_BYTES;
        let out = self.call(input)?;
        if out.result != 0 {
            bail!("read_key {} failed result=0x{:x}", key, out.result);
        }
        let n = (dsize as usize).min(32);
        Ok((dtype, out.bytes[..n].to_vec()))
    }

    pub fn write_key(&self, key: &str, data: &[u8]) -> Result<()> {
        let (dtype, dsize) = self.key_info(key)?;
        if data.len() > dsize as usize {
            bail!("write_key {} payload {}B exceeds size {}B", key, data.len(), dsize);
        }
        let mut input: SMCKeyData = unsafe { zeroed() };
        input.key = fourcc(key)?;
        input.key_info.data_size = dsize;
        input.key_info.data_type = dtype;
        input.data8 = SMC_CMD_WRITE_BYTES;
        input.bytes[..data.len()].copy_from_slice(data);
        let out = self.call(input)?;
        if out.result != 0 {
            bail!(
                "write_key {} failed result=0x{:x} (root required?)",
                key,
                out.result
            );
        }
        Ok(())
    }

    pub fn read_fpe2(&self, key: &str) -> Result<f32> {
        let (_, bytes) = self.read_key(key)?;
        if bytes.len() < 2 {
            bail!("{} too short", key);
        }
        let raw = u16::from_be_bytes([bytes[0], bytes[1]]);
        Ok(raw as f32 / 4.0)
    }

    pub fn read_flt(&self, key: &str) -> Result<f32> {
        let (_, bytes) = self.read_key(key)?;
        if bytes.len() < 4 {
            bail!("{} too short", key);
        }
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Read a numeric SMC key, decoding it based on the key's reported type.
    /// Apple Silicon returns most numeric values as `flt`; Intel mostly `fpe2`/`sp78`.
    pub fn read_numeric(&self, key: &str) -> Result<f32> {
        let (dtype, bytes) = self.read_key(key)?;
        decode_numeric(dtype, &bytes)
            .ok_or_else(|| anyhow!("{key} unsupported numeric type {}", fourcc_to_string(dtype)))
    }

    pub fn write_numeric(&self, key: &str, val: f32) -> Result<()> {
        let (dtype, dsize) = self.key_info(key)?;
        let bytes = encode_numeric(dtype, dsize, val)
            .ok_or_else(|| anyhow!("{key} unsupported numeric type {}", fourcc_to_string(dtype)))?;
        self.write_key(key, &bytes)
    }

    pub fn read_u8(&self, key: &str) -> Result<u8> {
        let (_, bytes) = self.read_key(key)?;
        if bytes.is_empty() {
            bail!("{} empty", key);
        }
        Ok(bytes[0])
    }

    pub fn read_u16(&self, key: &str) -> Result<u16> {
        let (_, bytes) = self.read_key(key)?;
        if bytes.len() < 2 {
            bail!("{} too short", key);
        }
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub fn read_u32(&self, key: &str) -> Result<u32> {
        let (_, bytes) = self.read_key(key)?;
        if bytes.len() < 4 {
            bail!("{} too short", key);
        }
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub fn read_string(&self, key: &str) -> Result<String> {
        let (_, bytes) = self.read_key(key)?;
        Ok(String::from_utf8_lossy(&bytes)
            .trim_end_matches('\0')
            .trim()
            .to_string())
    }

    pub fn write_fpe2(&self, key: &str, val: f32) -> Result<()> {
        let raw = (val * 4.0).round().clamp(0.0, 65535.0) as u16;
        self.write_key(key, &raw.to_be_bytes())
    }

    pub fn write_u8(&self, key: &str, val: u8) -> Result<()> {
        self.write_key(key, &[val])
    }

    pub fn fan_count(&self) -> u8 {
        for k in ["FNum", "F   "] {
            if let Ok(n) = self.read_u8(k)
                && n > 0 && n <= 16 {
                    return n;
                }
        }
        // Probe individual fan keys as a fallback.
        let mut count = 0u8;
        for i in 0..16 {
            if self.read_numeric(&format!("F{i}Ac")).is_ok() {
                count = i + 1;
            } else if i > 0 {
                break;
            }
        }
        count
    }

    pub fn fans(&self) -> Result<Vec<FanInfo>> {
        let count = self.fan_count();
        let mut fans = Vec::new();
        for i in 0..count {
            let name = self.read_string(&format!("F{i}ID")).ok();
            let actual = self.read_numeric(&format!("F{i}Ac")).ok();
            let min = self.read_numeric(&format!("F{i}Mn")).ok();
            let max = self.read_numeric(&format!("F{i}Mx")).ok();
            let target = self.read_numeric(&format!("F{i}Tg")).ok();
            let safe = self.read_numeric(&format!("F{i}Sf")).ok();
            let mode = self.read_u8(&format!("F{i}Md")).ok();
            fans.push(FanInfo {
                index: i,
                name,
                actual,
                min,
                max,
                target,
                safe,
                mode,
            });
        }
        Ok(fans)
    }

    /// Iterate every SMC key by index, returning the four-character key strings.
    pub fn list_keys(&self) -> Result<Vec<String>> {
        let total = self.read_u32("#KEY").unwrap_or(0);
        let mut out = Vec::with_capacity(total as usize);
        for i in 0..total {
            let mut input: SMCKeyData = unsafe { zeroed() };
            input.data8 = SMC_CMD_READ_INDEX;
            input.data32 = i;
            let Ok(o) = self.call(input) else { continue };
            if o.result != 0 {
                continue;
            }
            out.push(fourcc_to_string(o.key));
        }
        Ok(out)
    }

    pub fn temperatures(&self) -> Vec<TempReading> {
        // Apple Silicon temperature SMC keys differ from Intel.
        // We probe a broad set and keep keys that return a plausible reading.
        let candidates: &[(&str, &str)] = &[
            // Apple Silicon (M-series) CPU clusters / GPU / SOC
            ("Tp01", "CPU P-core 1"),
            ("Tp05", "CPU P-core 2"),
            ("Tp09", "CPU P-core 3"),
            ("Tp0D", "CPU P-core 4"),
            ("Tp0b", "CPU P-cluster"),
            ("Tp0f", "CPU P-cluster"),
            ("Tp0j", "CPU P-cluster"),
            ("Tp0n", "CPU P-cluster"),
            ("Tp0r", "CPU P-cluster"),
            ("Tp0v", "CPU P-cluster"),
            ("Tp0z", "CPU P-cluster"),
            ("Tp1d", "CPU P-cluster"),
            ("Tp1h", "CPU P-cluster"),
            ("Tp1l", "CPU P-cluster"),
            ("Tp1p", "CPU P-cluster"),
            ("Tp1t", "CPU P-cluster"),
            ("Tp1x", "CPU P-cluster"),
            ("Tp0T", "CPU E-core"),
            ("Tp0X", "CPU E-core"),
            ("Tg05", "GPU"),
            ("Tg0D", "GPU"),
            ("Tg0L", "GPU"),
            ("Tg0T", "GPU"),
            ("Tg0d", "GPU cluster"),
            ("Tg0f", "GPU cluster"),
            ("Tg0h", "GPU cluster"),
            ("Tg0j", "GPU cluster"),
            ("Tg0l", "GPU cluster"),
            ("Tg0n", "GPU cluster"),
            ("Tg0p", "GPU"),
            ("Tg0z", "GPU"),
            ("TaLP", "Airflow left"),
            ("TaRF", "Airflow right"),
            ("TH0x", "NAND"),
            ("TH0a", "NAND"),
            ("TB1T", "Battery"),
            ("Ts1P", "Touchpad"),
            ("Ts1S", "Sensor"),
            ("Tm02", "Memory"),
            ("Tm0p", "Memory"),
            ("Ts0S", "Mainboard"),
            ("Tc0a", "PMU"),
            // Intel legacy keys, in case we ever run on Intel Macs.
            ("TC0E", "CPU die"),
            ("TC0F", "CPU die"),
            ("TC0P", "CPU proximity"),
            ("TG0P", "GPU proximity"),
            ("TN0P", "Northbridge"),
        ];
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (key, label) in candidates {
            if let Ok(v) = self.read_numeric(key)
                && v.is_finite() && v > 1.0 && v < 130.0 && seen.insert(label.to_string()) {
                    out.push(TempReading {
                        key: (*key).to_string(),
                        label: (*label).to_string(),
                        celsius: v,
                    });
                }
        }
        out
    }

    /// Read system power statistics from SMC (in watts).
    /// On Apple Silicon the live keys are typically `PSTR` (total system),
    /// `PCPC` / `PCPT` (CPU), and `PGPC` / `PGPG` (GPU). Returns `None` for
    /// keys this Mac does not expose.
    pub fn power(&self) -> PowerInfo {
        let mut p = PowerInfo::default();
        for k in ["PSTR", "PSYS"] {
            if let Ok(v) = self.read_numeric(k)
                && v.is_finite() && v > 0.0 && v < 1000.0 {
                    p.system_watts = Some(v);
                    break;
                }
        }
        for k in ["PCPC", "PCPT", "PC0C"] {
            if let Ok(v) = self.read_numeric(k)
                && v.is_finite() && (0.0..500.0).contains(&v) {
                    p.cpu_watts = Some(v);
                    break;
                }
        }
        for k in ["PGPC", "PGPG", "PG0R"] {
            if let Ok(v) = self.read_numeric(k)
                && v.is_finite() && (0.0..500.0).contains(&v) {
                    p.gpu_watts = Some(v);
                    break;
                }
        }
        for k in ["IB0R", "BBIR"] {
            if let Ok(v) = self.read_numeric(k)
                && v.is_finite() {
                    p.battery_amperes = Some(v);
                    break;
                }
        }
        p
    }

    /// Auto-discover every temperature sensor (T*) on this machine.
    pub fn temperatures_full(&self) -> Vec<TempReading> {
        let keys = self.list_keys().unwrap_or_default();
        let mut out = Vec::new();
        for k in keys {
            if !k.starts_with('T') {
                continue;
            }
            if let Ok(v) = self.read_numeric(&k)
                && v.is_finite() && v > 1.0 && v < 130.0 {
                    out.push(TempReading {
                        key: k.clone(),
                        label: label_for(&k).into(),
                        celsius: v,
                    });
                }
        }
        out
    }
}

fn label_for(key: &str) -> &'static str {
    if key.starts_with("Tp") {
        "CPU"
    } else if key.starts_with("Tg") {
        "GPU"
    } else if key.starts_with("Tm") {
        "Memory"
    } else if key.starts_with("TB") {
        "Battery"
    } else if key.starts_with("TaLP") || key.starts_with("TaRF") {
        "Airflow"
    } else if key.starts_with("TH") {
        "NAND"
    } else if key.starts_with("Ts") {
        "Sensor"
    } else if key.starts_with("Tc") {
        "PMU"
    } else if key.starts_with("TC") {
        "CPU (Intel)"
    } else if key.starts_with("TG") {
        "GPU (Intel)"
    } else {
        "Other"
    }
}

#[cfg(target_os = "macos")]
impl Drop for Smc {
    fn drop(&mut self) {
        unsafe {
            IOServiceClose(self.conn);
        }
    }
}

// ----- Stubs for non-macOS targets so the crate still compiles. -----

#[cfg(not(target_os = "macos"))]
pub struct Smc;

#[cfg(not(target_os = "macos"))]
impl Smc {
    pub fn open() -> Result<Self> {
        bail!("SMC is only available on macOS")
    }
    pub fn fans(&self) -> Result<Vec<FanInfo>> {
        Ok(Vec::new())
    }
    pub fn temperatures(&self) -> Vec<TempReading> {
        Vec::new()
    }
    pub fn write_fpe2(&self, _key: &str, _val: f32) -> Result<()> {
        bail!("SMC write only available on macOS")
    }
    pub fn write_u8(&self, _key: &str, _val: u8) -> Result<()> {
        bail!("SMC write only available on macOS")
    }
    pub fn write_numeric(&self, _key: &str, _val: f32) -> Result<()> {
        bail!("SMC write only available on macOS")
    }
    pub fn read_key(&self, _key: &str) -> Result<(u32, Vec<u8>)> {
        bail!("SMC read only available on macOS")
    }
    pub fn temperatures_full(&self) -> Vec<TempReading> {
        Vec::new()
    }
    pub fn power(&self) -> PowerInfo {
        PowerInfo::default()
    }
}

// ----- CLI helpers (used by subcommands in main.rs) -----

pub fn dump_keys_filtered(prefix: Option<&str>, type_filter: Option<&str>) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let smc = Smc::open()?;
        let total = smc.read_u32("#KEY").unwrap_or(0);
        let pfx = prefix.map(|s| s.to_string());
        let want_type = type_filter.map(|s| s.trim().to_string());
        let mut emitted = 0usize;
        for i in 0..total {
            let mut input: SMCKeyData = unsafe { zeroed() };
            input.data8 = SMC_CMD_READ_INDEX;
            input.data32 = i;
            let Ok(out) = smc.call(input) else { continue };
            if out.result != 0 {
                continue;
            }
            let key = fourcc_to_string(out.key);
            if let Some(p) = &pfx {
                if !key.starts_with(p.as_str()) {
                    continue;
                }
            }
            let label_key = &key;
            let Ok((t, sz)) = smc.key_info(label_key) else {
                continue;
            };
            let type_str = fourcc_to_string(t);
            if let Some(want) = &want_type {
                if type_str.trim() != want.as_str() {
                    continue;
                }
            }
            println!("{:04} {:>4} type={} size={}", i, label_key, type_str, sz);
            emitted += 1;
        }
        eprintln!(
            "{emitted} key(s){}{}",
            pfx.as_ref()
                .map(|p| format!(" with prefix '{p}'"))
                .unwrap_or_default(),
            want_type
                .as_ref()
                .map(|t| format!(" of type '{t}'"))
                .unwrap_or_default(),
        );
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (prefix, type_filter);
        bail!("SMC is only available on macOS")
    }
}

pub fn dump_keys() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let smc = Smc::open()?;
        let total = smc.read_u32("#KEY").unwrap_or(0);
        println!("SMC reports #KEY = {total}");
        for i in 0..total {
            let mut input: SMCKeyData = unsafe { zeroed() };
            input.data8 = SMC_CMD_READ_INDEX;
            input.data32 = i;
            let Ok(out) = smc.call(input) else { continue };
            if out.result != 0 {
                continue;
            }
            let key = fourcc_to_string(out.key);
            let label_key = &key;
            match smc.key_info(label_key) {
                Ok((t, sz)) => println!(
                    "{:04} {:>4} type={} size={}",
                    i,
                    label_key,
                    fourcc_to_string(t),
                    sz
                ),
                Err(_) => println!("{:04} {:>4} (no info)", i, label_key),
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        bail!("SMC is only available on macOS")
    }
}

pub fn dump_fans_json() -> Result<()> {
    let smc = Smc::open()?;
    let fans = smc.fans()?;
    let json: Vec<_> = fans
        .iter()
        .map(|f| {
            serde_json::json!({
                "index": f.index,
                "name": f.name,
                "actual_rpm": f.actual,
                "min_rpm": f.min,
                "max_rpm": f.max,
                "target_rpm": f.target,
                "safe_rpm": f.safe,
                "mode": f.mode,
                "mode_label": f.mode.map(|m| if m == 0 { "auto" } else { "forced" }),
            })
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&json)?);
    Ok(())
}

pub fn dump_fans_table() -> Result<()> {
    let smc = Smc::open()?;
    let fans = smc.fans()?;
    println!("{:<5}{:>10}{:>10}{:>8}{:>8}{:>10}", "INDEX", "RPM", "TARGET", "MIN", "MAX", "MODE");
    for f in &fans {
        let pf = |v: Option<f32>| v.map(|n| format!("{n:.0}")).unwrap_or("-".into());
        let mode = match f.mode {
            Some(0) => "auto",
            Some(_) => "forced",
            None => "?",
        };
        println!(
            "{:<5}{:>10}{:>10}{:>8}{:>8}{:>10}",
            f.index,
            pf(f.actual),
            pf(f.target),
            pf(f.min),
            pf(f.max),
            mode,
        );
    }
    Ok(())
}

pub fn dump_temps_table() -> Result<()> {
    let smc = Smc::open()?;
    let mut temps = smc.temperatures();
    temps.sort_by(|a, b| {
        b.celsius
            .partial_cmp(&a.celsius)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    println!("{:<6}{:<18}{:>8}", "KEY", "LABEL", "C");
    for t in &temps {
        println!("{:<6}{:<18}{:>8.1}", t.key, t.label, t.celsius);
    }
    Ok(())
}

pub fn dump_temps_json() -> Result<()> {
    let smc = Smc::open()?;
    let temps = smc.temperatures();
    let json: Vec<_> = temps
        .iter()
        .map(|t| {
            serde_json::json!({
                "key": t.key,
                "label": t.label,
                "celsius": t.celsius,
            })
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&json)?);
    Ok(())
}

fn resolve_fan_spec(spec: &str) -> Result<Vec<u8>> {
    if spec == "all" {
        let smc = Smc::open()?;
        let fans = smc.fans()?;
        if fans.is_empty() {
            bail!("no fans detected; nothing to set");
        }
        return Ok(fans.iter().map(|f| f.index).collect());
    }
    parse_fan_spec_static(spec)
}

/// Parse the non-"all" forms of a fan spec ("0", "0,1", "0,1,2"). Pure function,
/// no SMC access. Returns Vec<u8> with duplicates removed in insertion order.
fn parse_fan_spec_static(spec: &str) -> Result<Vec<u8>> {
    if spec.contains(',') {
        let mut out: Vec<u8> = Vec::new();
        for part in spec.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let n: u8 = trimmed
                .parse()
                .map_err(|_| anyhow!("invalid fan index '{trimmed}' in '{spec}'"))?;
            if !out.contains(&n) {
                out.push(n);
            }
        }
        if out.is_empty() {
            bail!("comma list '{spec}' contained no valid fan indices");
        }
        return Ok(out);
    }
    let idx: u8 = spec
        .parse()
        .map_err(|_| anyhow!("fan must be a number, comma-list, or 'all', got '{spec}'"))?;
    Ok(vec![idx])
}

pub fn cli_set_mode_multi(spec: &str, mode: u8) -> Result<()> {
    if mode > 1 {
        bail!("mode must be 0 (auto) or 1 (forced)");
    }
    let smc = Smc::open()?;
    for fan in resolve_fan_spec(spec)? {
        smc.write_u8(&format!("F{fan}Md"), mode)?;
        println!("fan {fan} mode set to {mode}");
    }
    Ok(())
}

pub fn cli_set_rpm_multi(spec: &str, rpm: f32) -> Result<()> {
    if !rpm.is_finite() || !(0.0..=20_000.0).contains(&rpm) {
        bail!("rpm out of range: {rpm}");
    }
    let smc = Smc::open()?;
    for fan in resolve_fan_spec(spec)? {
        smc.write_u8(&format!("F{fan}Md"), 1).map_err(|e| {
            anyhow!("failed to switch fan {fan} into forced mode: {e}")
        })?;
        smc.write_numeric(&format!("F{fan}Tg"), rpm)?;
        println!("fan {fan} target RPM set to {rpm}");
    }
    Ok(())
}

pub fn cli_set_mode(fan: u8, mode: u8) -> Result<()> {
    if mode > 1 {
        bail!("mode must be 0 (auto) or 1 (forced)");
    }
    let smc = Smc::open()?;
    smc.write_u8(&format!("F{fan}Md"), mode)?;
    println!("fan {fan} mode set to {mode}");
    Ok(())
}

pub fn cli_set_rpm(fan: u8, rpm: f32) -> Result<()> {
    if !rpm.is_finite() || !(0.0..=20000.0).contains(&rpm) {
        bail!("rpm out of range: {rpm}");
    }
    let smc = Smc::open()?;
    smc.write_u8(&format!("F{fan}Md"), 1).map_err(|e| {
        anyhow!("failed to switch fan {fan} into forced mode: {e}")
    })?;
    smc.write_numeric(&format!("F{fan}Tg"), rpm)?;
    println!("fan {fan} target RPM set to {rpm}");
    Ok(())
}

pub fn cli_read_json(key: &str) -> Result<()> {
    let smc = Smc::open()?;
    let (dtype, bytes) = smc.read_key(key)?;
    let type_str = fourcc_to_string(dtype);
    let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
    let mut decoded = serde_json::Map::new();
    if let Some(v) = decode_numeric(dtype, &bytes) {
        decoded.insert("as_type".into(), serde_json::json!(v));
    }
    if bytes.len() == 4 {
        let f = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        decoded.insert("as_flt_le".into(), serde_json::json!(f));
    }
    if bytes.len() >= 2 {
        let u = u16::from_be_bytes([bytes[0], bytes[1]]);
        decoded.insert("as_ui16_be".into(), serde_json::json!(u));
        decoded.insert("as_fpe2".into(), serde_json::json!(u as f32 / 4.0));
    }
    if !bytes.is_empty() {
        decoded.insert("as_ui8".into(), serde_json::json!(bytes[0]));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "key": key,
            "type": type_str.trim(),
            "type_raw_hex": format!("0x{:08x}", dtype),
            "size": bytes.len(),
            "bytes_hex": hex,
            "decoded": serde_json::Value::Object(decoded),
        }))?
    );
    Ok(())
}

pub fn cli_read(key: &str) -> Result<()> {
    let smc = Smc::open()?;
    let (dtype, bytes) = smc.read_key(key)?;
    println!("key      = {key}");
    println!("type     = {} (0x{:08x})", fourcc_to_string(dtype), dtype);
    println!("size     = {}", bytes.len());
    println!(
        "bytes    = {}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
    );
    if bytes.len() == 4 {
        let f = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        println!("as flt   = {f}");
    }
    if bytes.len() == 2 {
        let u = u16::from_be_bytes([bytes[0], bytes[1]]);
        println!("as ui16  = {u}");
        println!("as fpe2  = {}", u as f32 / 4.0);
    }
    if bytes.len() == 1 {
        println!("as ui8   = {}", bytes[0]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> u32 {
        fourcc(s).unwrap()
    }

    #[test]
    fn decode_flt_little_endian() {
        // 1002.67 as f32 LE
        let v = decode_numeric(t("flt "), &[0x1f, 0xab, 0x7a, 0x44]).unwrap();
        assert!((v - 1002.67).abs() < 0.01, "got {v}");
    }

    #[test]
    fn decode_fpe2_big_endian_quarter() {
        // 0x07d0 = 2000, /4 = 500.0
        let v = decode_numeric(t("fpe2"), &[0x07, 0xd0]).unwrap();
        assert!((v - 500.0).abs() < 0.001);
    }

    #[test]
    fn decode_sp78_negative() {
        // -25.5 → -6528 = 0xe680 (i16 BE)
        let v = decode_numeric(t("sp78"), &[0xe6, 0x80]).unwrap();
        assert!((v - -25.5).abs() < 0.01, "got {v}");
    }

    #[test]
    fn decode_ui8_plain() {
        let v = decode_numeric(t("ui8 "), &[42]).unwrap();
        assert_eq!(v, 42.0);
    }

    #[test]
    fn decode_ui16_big_endian() {
        let v = decode_numeric(t("ui16"), &[0x12, 0x34]).unwrap();
        assert_eq!(v, 0x1234 as f32);
    }

    #[test]
    fn encode_flt_roundtrip() {
        let bytes = encode_numeric(t("flt "), 4, 1234.5).unwrap();
        assert_eq!(bytes.len(), 4);
        let back = decode_numeric(t("flt "), &bytes).unwrap();
        assert!((back - 1234.5).abs() < 0.001);
    }

    #[test]
    fn encode_fpe2_roundtrip() {
        let bytes = encode_numeric(t("fpe2"), 2, 2500.0).unwrap();
        let back = decode_numeric(t("fpe2"), &bytes).unwrap();
        assert!((back - 2500.0).abs() < 0.26);
    }

    #[test]
    fn encode_ui8_clamp_high() {
        // Out-of-range high should clamp to 255, not wrap.
        let bytes = encode_numeric(t("ui8 "), 1, 9999.0).unwrap();
        assert_eq!(bytes, vec![255]);
    }

    #[test]
    fn encode_ui8_clamp_low() {
        let bytes = encode_numeric(t("ui8 "), 1, -42.0).unwrap();
        assert_eq!(bytes, vec![0]);
    }

    #[test]
    fn encode_sp78_negative_roundtrip() {
        let bytes = encode_numeric(t("sp78"), 2, -10.5).unwrap();
        let back = decode_numeric(t("sp78"), &bytes).unwrap();
        assert!((back - -10.5).abs() < 0.01);
    }

    #[test]
    fn encode_ui16_roundtrip() {
        let bytes = encode_numeric(t("ui16"), 2, 12345.0).unwrap();
        let back = decode_numeric(t("ui16"), &bytes).unwrap();
        assert_eq!(back, 12345.0);
    }

    #[test]
    fn encode_ui16_clamps_high() {
        let bytes = encode_numeric(t("ui16"), 2, 100_000.0).unwrap();
        let back = decode_numeric(t("ui16"), &bytes).unwrap();
        assert_eq!(back, 65535.0);
    }

    #[test]
    fn encode_unknown_type_returns_none() {
        let dtype = 0x7a7a7a7a; // 'zzzz'
        assert!(encode_numeric(dtype, 4, 1.0).is_none());
    }

    #[test]
    fn encode_fp88_roundtrip() {
        let bytes = encode_numeric(t("fp88"), 2, 123.5).unwrap();
        let back = decode_numeric(t("fp88"), &bytes).unwrap();
        assert!((back - 123.5).abs() < 0.01);
    }

    #[test]
    fn parse_hex_accepts_spaces_and_compact() {
        assert_eq!(parse_hex("1f ab 7a 44").unwrap(), vec![0x1f, 0xab, 0x7a, 0x44]);
        assert_eq!(parse_hex("1fab7a44").unwrap(), vec![0x1f, 0xab, 0x7a, 0x44]);
        assert_eq!(parse_hex("").unwrap(), Vec::<u8>::new());
        assert_eq!(parse_hex("  ").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn parse_hex_rejects_odd_length() {
        assert!(parse_hex("abc").is_err());
        assert!(parse_hex("1f a").is_err()); // 3 hex chars after stripping spaces
    }

    #[test]
    fn parse_hex_rejects_non_hex_chars() {
        assert!(parse_hex("zzzz").is_err());
        assert!(parse_hex("12gh").is_err());
    }

    #[test]
    fn fourcc_padded_pads_short_types() {
        // "flt" → "flt " → 0x666c7420
        assert_eq!(fourcc_padded("flt").unwrap(), 0x666c7420);
        assert_eq!(fourcc_padded("flt ").unwrap(), 0x666c7420);
        assert_eq!(fourcc_padded("ui8").unwrap(), 0x75693820);
        // Already 4 chars: pass through
        assert_eq!(fourcc_padded("fpe2").unwrap(), 0x66706532);
    }

    #[test]
    fn fourcc_padded_rejects_too_long() {
        assert!(fourcc_padded("toolong").is_err());
    }

    #[test]
    fn decode_ioft_64bit_fixed() {
        // 100.0 in Q48.16: 100 << 16 = 0x640000 little-endian
        let bytes = [0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00];
        let v = decode_numeric(t("ioft"), &bytes).unwrap();
        assert!((v - 100.0).abs() < 0.001);
    }

    #[test]
    fn fourcc_roundtrip() {
        assert_eq!(fourcc_to_string(t("F0Ac")), "F0Ac");
        assert_eq!(fourcc_to_string(t("PSTR")), "PSTR");
    }

    #[test]
    fn fourcc_rejects_wrong_length() {
        assert!(fourcc("ABC").is_err());
        assert!(fourcc("ABCDE").is_err());
    }

    #[test]
    fn decode_short_buffer_returns_none() {
        assert!(decode_numeric(t("flt "), &[0x00, 0x01]).is_none());
        assert!(decode_numeric(t("fpe2"), &[]).is_none());
    }

    #[test]
    fn fan_spec_single_index() {
        assert_eq!(parse_fan_spec_static("0").unwrap(), vec![0]);
        assert_eq!(parse_fan_spec_static("7").unwrap(), vec![7]);
    }

    #[test]
    fn fan_spec_comma_list() {
        assert_eq!(parse_fan_spec_static("0,1,2").unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn fan_spec_comma_list_with_whitespace() {
        assert_eq!(parse_fan_spec_static("0, 1 ,2").unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn fan_spec_dedupes() {
        assert_eq!(parse_fan_spec_static("0,0,1,1,2").unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn fan_spec_empty_list_is_error() {
        assert!(parse_fan_spec_static(",,").is_err());
        assert!(parse_fan_spec_static(",").is_err());
    }

    #[test]
    fn fan_spec_garbage_token_is_error() {
        assert!(parse_fan_spec_static("0,bogus,2").is_err());
        assert!(parse_fan_spec_static("garbage").is_err());
    }

    #[test]
    fn fan_spec_preserves_caller_order() {
        // We don't sort — caller asked for 2 before 0 explicitly.
        assert_eq!(parse_fan_spec_static("2,0,1").unwrap(), vec![2, 0, 1]);
    }

    #[test]
    fn decode_unknown_type_returns_none() {
        // 'zzzz'
        let dtype = 0x7a7a7a7a;
        assert!(decode_numeric(dtype, &[1, 2, 3, 4]).is_none());
    }
}
