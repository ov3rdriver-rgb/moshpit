//! Spout's protocol on Windows (as the Spout 2 SDK lays it out; none of its code):
//! - `SpoutSenderNames`: shared memory holding the sender names, 256 bytes each, sorted, ended by an empty slot;
//! - one shared memory per sender, named after it, holding `SharedTextureInfo` (the texture's legacy shared handle,
//!   size, DXGI format, usage, a description: the sender's executable, and a partner id);
//! - `ActiveSenderName`: 256 bytes, the sender receivers take by default;
//! - each shared memory is guarded by a mutex named `<name>_mutex`, and the texture by `<sender>_SpoutAccessMutex`.

use std::ffi::{CString, c_void};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIResource};
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::{CreateMutexA, ReleaseMutex, WaitForSingleObject};
use windows::core::{Interface, PCSTR};

const NAME_LEN: usize = 256;
const MAX_SENDERS: usize = 64;
const INFO_SIZE: usize = 280;
const NAMES: &str = "SpoutSenderNames";
const ACTIVE: &str = "ActiveSenderName";

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

fn err(what: &str, e: windows::core::Error) -> String {
    format!("Spout: {what}: {e}")
}

/// A named shared memory and its mutex.
struct Shm {
    map: HANDLE,
    view: *mut u8,
    size: usize,
    mutex: HANDLE,
}

unsafe impl Send for Shm {}

impl Shm {
    /// Create it at `size` bytes, or open it when it exists (at its own size).
    fn create(name: &str, size: usize) -> Result<Shm, String> {
        let n = cstr(name);
        unsafe {
            let map = CreateFileMappingA(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size as u32, PCSTR::from_raw(n.as_ptr() as *const u8)).map_err(|e| err(name, e))?;
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            Shm::view(name, map, if existed { None } else { Some(size) })
        }
    }

    /// Open it if something made it.
    fn open(name: &str) -> Option<Shm> {
        let n = cstr(name);
        unsafe {
            let map = OpenFileMappingA(FILE_MAP_ALL_ACCESS.0, false, PCSTR::from_raw(n.as_ptr() as *const u8)).ok()?;
            Shm::view(name, map, None).ok()
        }
    }

    unsafe fn view(name: &str, map: HANDLE, size: Option<usize>) -> Result<Shm, String> {
        unsafe {
            let v = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, 0);
            if v.Value.is_null() {
                let _ = CloseHandle(map);
                return Err(format!("Spout: can't map {name}"));
            }
            let size = size.unwrap_or_else(|| {
                let mut info = MEMORY_BASIC_INFORMATION::default();
                VirtualQuery(Some(v.Value), &mut info, size_of::<MEMORY_BASIC_INFORMATION>());
                info.RegionSize
            });
            let m = cstr(&format!("{name}_mutex"));
            let mutex = CreateMutexA(None, false, PCSTR::from_raw(m.as_ptr() as *const u8)).map_err(|e| err(name, e))?;
            Ok(Shm { map, view: v.Value as *mut u8, size, mutex })
        }
    }

    /// The bytes, while the mutex is held (None when another process holds it too long).
    fn with<R>(&self, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        unsafe {
            let w = WaitForSingleObject(self.mutex, 100);
            if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                return None;
            }
            let r = f(std::slice::from_raw_parts_mut(self.view, self.size));
            let _ = ReleaseMutex(self.mutex);
            Some(r)
        }
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.view as *mut c_void });
            let _ = CloseHandle(self.map);
            let _ = CloseHandle(self.mutex);
        }
    }
}

fn read_name(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn write_name(b: &mut [u8], s: &str) {
    b.fill(0);
    let n = s.len().min(b.len() - 1);
    b[..n].copy_from_slice(&s.as_bytes()[..n]);
}

fn read_names(b: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for slot in b.chunks_exact(NAME_LEN).take(MAX_SENDERS) {
        if slot[0] == 0 {
            break;
        }
        out.push(read_name(slot));
    }
    out
}

fn write_names(b: &mut [u8], names: &[String]) {
    let slots = (b.len() / NAME_LEN).min(MAX_SENDERS);
    for (i, slot) in b.chunks_exact_mut(NAME_LEN).take(slots).enumerate() {
        match names.get(i) {
            Some(n) => write_name(slot, n),
            None => {
                slot[0] = 0;
                if i > names.len() {
                    break;
                }
            }
        }
    }
}

pub fn senders() -> Vec<String> {
    Shm::open(NAMES).and_then(|s| s.with(|b| read_names(b))).unwrap_or_default()
}

pub fn active() -> Option<String> {
    let n = Shm::open(ACTIVE)?.with(|b| read_name(&b[..NAME_LEN.min(b.len())]))?;
    (!n.is_empty()).then_some(n)
}

fn device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let mut last = String::new();
    for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut dev = None;
        let mut ctx = None;
        let r = unsafe { D3D11CreateDevice(None::<&IDXGIAdapter>, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)) };
        match (r, dev, ctx) {
            (Ok(()), Some(d), Some(c)) => return Ok((d, c)),
            (Err(e), _, _) => last = e.to_string(),
            _ => {}
        }
    }
    Err(format!("Spout: no DirectX 11 device ({last})"))
}

/// A registered sender and its texture.
pub struct Spout {
    name: String,
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    tex: Option<(ID3D11Texture2D, usize, usize)>,
    info: Shm,
    names: Shm,
    active: Shm,
    access: HANDLE,
    bgra: Vec<u8>,
}

unsafe impl Send for Spout {}

impl Spout {
    pub fn new(want: &str) -> Result<Spout, String> {
        let (device, ctx) = device()?;
        let names = Shm::create(NAMES, MAX_SENDERS * NAME_LEN)?;
        let active = Shm::create(ACTIVE, NAME_LEN)?;
        // Take the name (or the first free name_2, name_3…) into the list.
        let name = names
            .with(|b| {
                let mut list = read_names(b);
                let mut name = want.to_string();
                let mut i = 2;
                while list.contains(&name) {
                    name = format!("{want}_{i}");
                    i += 1;
                }
                if list.len() >= (b.len() / NAME_LEN).min(MAX_SENDERS) {
                    return Err("Spout: too many senders".to_string());
                }
                list.push(name.clone());
                list.sort();
                write_names(b, &list);
                Ok(name)
            })
            .ok_or("Spout: its sender list is busy")??;
        let info = Shm::create(&name, INFO_SIZE)?;
        let a = cstr(&format!("{name}_SpoutAccessMutex"));
        let access = unsafe { CreateMutexA(None, false, PCSTR::from_raw(a.as_ptr() as *const u8)) }.map_err(|e| err("access mutex", e))?;
        active.with(|b| write_name(&mut b[..NAME_LEN], &name));
        Ok(Spout { name, device, ctx, tex: None, info, names, active, access, bgra: Vec::new() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Make the texture at this size and publish its handle.
    fn resize(&mut self, w: usize, h: usize) -> Result<(), String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let mut tex = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex)) }.map_err(|e| err("texture", e))?;
        let tex = tex.ok_or("Spout: no texture")?;
        let handle = unsafe { tex.cast::<IDXGIResource>().and_then(|r| r.GetSharedHandle()) }.map_err(|e| err("shared handle", e))?;
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        self.info
            .with(|b| {
                b[..INFO_SIZE].fill(0);
                let put = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
                put(b, 0, handle.0 as usize as u32);
                put(b, 4, w as u32);
                put(b, 8, h as u32);
                put(b, 12, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32);
                put(b, 16, D3D11_USAGE_DEFAULT.0 as u32);
                write_name(&mut b[20..276], &exe);
            })
            .ok_or("Spout: its sender info is busy")?;
        self.tex = Some((tex, w, h));
        Ok(())
    }

    /// Write a frame. Ok(false) when a receiver held the texture too long (the frame is skipped).
    pub fn send(&mut self, w: usize, h: usize, rgba: &[u8]) -> Result<bool, String> {
        if self.tex.as_ref().is_none_or(|t| t.1 != w || t.2 != h) {
            self.resize(w, h)?;
        }
        self.bgra.resize(w * h * 4, 0);
        for (o, i) in self.bgra.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            o.copy_from_slice(&[i[2], i[1], i[0], i[3]]);
        }
        let (tex, _, _) = self.tex.as_ref().unwrap();
        unsafe {
            let wait = WaitForSingleObject(self.access, 4);
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                return Ok(false);
            }
            self.ctx.UpdateSubresource(tex, 0, None, self.bgra.as_ptr() as *const c_void, (w * 4) as u32, 0);
            self.ctx.Flush();
            let _ = ReleaseMutex(self.access);
        }
        Ok(true)
    }
}

impl Drop for Spout {
    fn drop(&mut self) {
        let name = self.name.clone();
        let left = self.names.with(|b| {
            let mut list = read_names(b);
            list.retain(|n| *n != name);
            write_names(b, &list);
            list
        });
        self.active.with(|b| {
            if read_name(&b[..NAME_LEN]) == name {
                write_name(&mut b[..NAME_LEN], left.as_ref().and_then(|l| l.first()).map(String::as_str).unwrap_or(""));
            }
        });
        unsafe {
            let _ = CloseHandle(self.access);
        }
    }
}

/// Receive as a Spout receiver: read the sender's info, open its texture on a device of our own, copy it out.
pub fn receive(name: &str) -> Result<(usize, usize, Vec<u8>), String> {
    let info = Shm::open(name).ok_or_else(|| format!("no Spout sender called {name}"))?;
    let (handle, w, h, format) = info
        .with(|b| {
            let get = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
            (get(0), get(4) as usize, get(8) as usize, get(12))
        })
        .ok_or("the sender's info is busy")?;
    let (device, ctx) = device()?;
    unsafe {
        let mut shared: Option<ID3D11Texture2D> = None;
        device.OpenSharedResource(HANDLE(handle as usize as *mut c_void), &mut shared).map_err(|e| err("open shared texture", e))?;
        let shared = shared.ok_or("no shared texture")?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(format as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging)).map_err(|e| err("staging texture", e))?;
        let staging = staging.ok_or("no staging texture")?;
        let a = cstr(&format!("{name}_SpoutAccessMutex"));
        let access = CreateMutexA(None, false, PCSTR::from_raw(a.as_ptr() as *const u8)).map_err(|e| err("access mutex", e))?;
        let _ = WaitForSingleObject(access, 100);
        ctx.CopyResource(&staging, &shared);
        let _ = ReleaseMutex(access);
        let _ = CloseHandle(access);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m)).map_err(|e| err("map", e))?;
        let mut out = vec![0u8; w * h * 4];
        let bgra = format == DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
        let rgba = format == DXGI_FORMAT_R8G8B8A8_UNORM.0 as u32;
        if !bgra && !rgba {
            ctx.Unmap(&staging, 0);
            return Err(format!("unsupported DXGI format {format}"));
        }
        for y in 0..h {
            let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
            for (o, i) in out[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                o.copy_from_slice(&if bgra { [i[2], i[1], i[0], i[3]] } else { [i[0], i[1], i[2], i[3]] });
            }
        }
        ctx.Unmap(&staging, 0);
        Ok((w, h, out))
    }
}
