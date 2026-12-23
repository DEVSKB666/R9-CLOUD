//! Runtime binding to the downloaded `r9stems` shim (libtorch + TorchScript).
//! Nothing links against libtorch at build time; the shim is opened with
//! `dlopen`/`LoadLibrary` only when the user separates a song.

use crate::stems::{StemModel, SOURCES};
use anyhow::{bail, ensure, Context, Result};
use std::ffi::{c_char, c_int, c_longlong, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// File name of the shim inside the runtime folder.
pub fn library_file_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "r9stems.dll"
    } else if cfg!(target_os = "macos") {
        "libr9stems.dylib"
    } else {
        "libr9stems.so"
    }
}

pub const SHIM_VERSION: i32 = 1;

type Version = unsafe extern "C" fn() -> c_int;
type LastError = unsafe extern "C" fn() -> *const c_char;
type Create = unsafe extern "C" fn(c_int, c_int) -> *mut c_void;
type Destroy = unsafe extern "C" fn(*mut c_void);
type UsesGpu = unsafe extern "C" fn(*mut c_void) -> c_int;
type LoadMemory = unsafe extern "C" fn(*mut c_void, *const c_char, c_longlong) -> c_int;
type Forward = unsafe extern "C" fn(*mut c_void, *const f32, c_int, *mut f32) -> c_int;

struct Api {
    last_error: LastError,
    create: Create,
    destroy: Destroy,
    uses_gpu: UsesGpu,
    load_memory: LoadMemory,
    forward: Forward,
}

/// libtorch does not unload cleanly, so each runtime stays loaded for the
/// process lifetime (as FL Studio does).
/// Whether the engine in `runtime_dir` can be opened on this computer.
pub fn check(runtime_dir: &Path) -> Result<()> {
    api(runtime_dir).map(|_| ())
}

fn api(runtime_dir: &Path) -> Result<&'static Api> {
    static LOADED: OnceLock<Mutex<Vec<(PathBuf, &'static Api)>>> = OnceLock::new();
    let loaded = LOADED.get_or_init(Default::default);
    let mut loaded = loaded.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, api)) = loaded.iter().find(|(p, _)| p == runtime_dir) {
        return Ok(api);
    }
    // LoadLibraryEx with LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR needs an absolute path.
    let path = std::path::absolute(runtime_dir.join(library_file_name()))?;
    ensure!(path.is_file(), "Stem separation runtime is not installed");
    let lib = open(&path)?;
    let lib: &'static libloading::Library = Box::leak(Box::new(lib));
    // SAFETY: symbol signatures match native/r9stems/r9stems.cpp.
    let api = unsafe {
        let version: Version = *lib.get(b"r9s_version\0")?;
        let found = version();
        ensure!(
            found == SHIM_VERSION,
            "Stem runtime version {found} is not supported (need {SHIM_VERSION}); reinstall it"
        );
        Api {
            last_error: *lib.get(b"r9s_last_error\0")?,
            create: *lib.get(b"r9s_create\0")?,
            destroy: *lib.get(b"r9s_destroy\0")?,
            uses_gpu: *lib.get(b"r9s_uses_gpu\0")?,
            load_memory: *lib.get(b"r9s_load_memory\0")?,
            forward: *lib.get(b"r9s_forward\0")?,
        }
    };
    let api: &'static Api = Box::leak(Box::new(api));
    loaded.push((runtime_dir.to_path_buf(), api));
    Ok(api)
}

#[cfg(windows)]
fn open(path: &Path) -> Result<libloading::Library> {
    use libloading::os::windows::{
        Library, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    };
    // Resolve libtorch DLLs from the shim's own folder, not PATH.
    let lib = unsafe {
        Library::load_with_flags(
            path,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    }
    .with_context(|| format!("Cannot load {}", path.display()))?;
    Ok(lib.into())
}

#[cfg(not(windows))]
fn open(path: &Path) -> Result<libloading::Library> {
    // SAFETY: loading a trusted, checksum-verified library we installed.
    unsafe { libloading::Library::new(path) }
        .with_context(|| format!("Cannot load {}", path.display()))
}

fn error(api: &Api, what: &str) -> anyhow::Error {
    // SAFETY: r9s_last_error returns a NUL-terminated thread-local string.
    let msg = unsafe { CStr::from_ptr((api.last_error)()) }
        .to_string_lossy()
        .into_owned();
    anyhow::anyhow!("{what}: {msg}")
}

pub struct TorchModel {
    api: &'static Api,
    handle: *mut c_void,
}

// The handle is only used from one thread at a time (`&mut self`).
unsafe impl Send for TorchModel {}

impl TorchModel {
    pub fn load(runtime_dir: &Path, model_file: &Path, threads: usize, use_gpu: bool) -> Result<Self> {
        let api = api(runtime_dir)?;
        let bytes = std::fs::read(model_file).context("Cannot read the stem model")?;
        // SAFETY: FFI into the shim; handle ownership moves into TorchModel.
        unsafe {
            let handle = (api.create)(threads as c_int, use_gpu as c_int);
            if handle.is_null() {
                return Err(error(api, "Cannot start stem runtime"));
            }
            let model = Self { api, handle };
            if (api.load_memory)(handle, bytes.as_ptr().cast(), bytes.len() as c_longlong) != 0 {
                return Err(error(api, "Cannot load stem model"));
            }
            Ok(model)
        }
    }

    pub fn uses_gpu(&self) -> bool {
        // SAFETY: valid handle for the lifetime of self.
        unsafe { (self.api.uses_gpu)(self.handle) != 0 }
    }
}

impl StemModel for TorchModel {
    fn forward(&mut self, input: &[f32], frames: usize, output: &mut [f32]) -> Result<()> {
        if input.len() != 2 * frames || output.len() != SOURCES * 2 * frames {
            bail!("Bad buffer sizes for stem model");
        }
        // SAFETY: buffers are sized as the shim expects ([2][T] in, [4][2][T] out).
        let rc = unsafe {
            (self.api.forward)(self.handle, input.as_ptr(), frames as c_int, output.as_mut_ptr())
        };
        if rc != 0 {
            return Err(error(self.api, "Stem separation failed"));
        }
        Ok(())
    }
}

impl Drop for TorchModel {
    fn drop(&mut self) {
        // SAFETY: handle came from r9s_create and is dropped once.
        unsafe { (self.api.destroy)(self.handle) }
    }
}
