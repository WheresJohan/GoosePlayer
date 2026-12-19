//! D3: upscaling and sharpening presets.
//!
//! The shader texts are carried inside the exe and written into
//! `<data folder>\shaders\`. Before mpv is told about a file, its SHA-256 is
//! compared with the value below; a file that differs is written again.
//!
//! Provenance (see THIRD_PARTY_NOTICES.md):
//! - `FSR.glsl`, AMD FidelityFX Super Resolution 1.1 ported to mpv by agyild,
//!   MIT. Gist 82219c545228d70c5604f865ce0b0ce5, revision f69ed591.
//! - `CAS.glsl`, AMD FidelityFX Contrast Adaptive Sharpening 1.2 port, MIT.
//!   Gist bbb4e58298b2f86aa24da3032a0d2ee6, revision 99d7dbeb.
//! - Anime4K v4.0.1 (commit 4029bf70), MIT except the two AutoDownscalePre
//!   files (Unlicense). Mode A (Fast), the set its own instructions name.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub struct ShaderFile {
    pub name: &'static str,
    pub text: &'static str,
    pub sha256: &'static str,
}

pub const CAS: &[ShaderFile] = &[ShaderFile {
    name: "CAS.glsl",
    text: include_str!("../shaders/CAS.glsl"),
    sha256: "e57728f44280244f0f4ff8e83d75f565da0dd3172de08aa611206bb72cfc9119",
}];

pub const FSR: &[ShaderFile] = &[ShaderFile {
    name: "FSR.glsl",
    text: include_str!("../shaders/FSR.glsl"),
    sha256: "9f178e6959025b4bf6cede2fab7c3bffd6c6893d1f0f445c0e0fb28def997442",
}];

pub const ANIME4K: &[ShaderFile] = &[
    ShaderFile {
        name: "Anime4K_Clamp_Highlights.glsl",
        text: include_str!("../shaders/Anime4K_Clamp_Highlights.glsl"),
        sha256: "a2a9bf7fbc1d75d09660ca2e701e4d7fb0cf5457b94da47e1825032fa2b3671a",
    },
    ShaderFile {
        name: "Anime4K_Restore_CNN_M.glsl",
        text: include_str!("../shaders/Anime4K_Restore_CNN_M.glsl"),
        sha256: "67ea3ed26539e8de3b7d307688535d2ff17e8d147e11dda0247da7770dbecf41",
    },
    ShaderFile {
        name: "Anime4K_Upscale_CNN_x2_M.glsl",
        text: include_str!("../shaders/Anime4K_Upscale_CNN_x2_M.glsl"),
        sha256: "716e02098a68f0d648761f2b96b4dd139e1cb09b174bb369fca3aa34328fff7e",
    },
    ShaderFile {
        name: "Anime4K_AutoDownscalePre_x2.glsl",
        text: include_str!("../shaders/Anime4K_AutoDownscalePre_x2.glsl"),
        sha256: "8c58291740146bd766a4d73f132775a797fe80f7d07919b5d767e27a5dc85656",
    },
    ShaderFile {
        name: "Anime4K_AutoDownscalePre_x4.glsl",
        text: include_str!("../shaders/Anime4K_AutoDownscalePre_x4.glsl"),
        sha256: "5af62d8cd844916dc1126613e13bad3beab195787f93a71200b47c6ec78f2e41",
    },
    ShaderFile {
        name: "Anime4K_Upscale_CNN_x2_S.glsl",
        text: include_str!("../shaders/Anime4K_Upscale_CNN_x2_S.glsl"),
        sha256: "4c53ec2e287908f7ee7bcb266b0170421626d663576468b7d7dafc62962649a4",
    },
];

/// D3.3: the page sends a preset name only; an unknown name is refused.
pub fn preset_files(preset: &str) -> Option<&'static [ShaderFile]> {
    match preset {
        "off" => Some(&[]),
        "sharpen" => Some(CAS),
        "fsr" => Some(FSR),
        "anime4k" => Some(ANIME4K),
        _ => None,
    }
}

pub fn hex_digest(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// D3.2: the folder the app owns for its shaders.
pub fn shader_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("shaders")
}

/// Write every file whose bytes or hash differ from the code's own copy.
/// Returns the folder. A write that fails is the caller's error to report.
pub fn ensure_shaders(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = shader_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("The shader folder could not be made: {e}"))?;
    for set in [CAS, FSR, ANIME4K] {
        for file in set {
            let path = dir.join(file.name);
            let up_to_date = std::fs::read(&path)
                .map(|bytes| hex_digest(&bytes) == file.sha256)
                .unwrap_or(false);
            if !up_to_date {
                std::fs::write(&path, file.text)
                    .map_err(|e| format!("{} could not be written: {e}", file.name))?;
            }
        }
    }
    Ok(dir)
}

/// The `glsl-shaders` value for a preset: absolute paths, empty for off.
/// mpv reads a path list here, and on Windows it splits one only at `;`.
pub fn preset_value(data_dir: &Path, preset: &str) -> Result<String, String> {
    let Some(files) = preset_files(preset) else {
        return Err("The player does not offer that upscaling preset.".into());
    };
    if files.is_empty() {
        return Ok(String::new());
    }
    let dir = ensure_shaders(data_dir)?;
    let paths: Vec<String> = files
        .iter()
        .map(|file| dir.join(file.name).to_string_lossy().to_string())
        .collect();
    Ok(paths.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_copy_matches_its_hash() {
        for set in [CAS, FSR, ANIME4K] {
            for file in set {
                assert_eq!(
                    hex_digest(file.text.as_bytes()),
                    file.sha256,
                    "{} does not match its recorded SHA-256",
                    file.name
                );
            }
        }
    }

    #[test]
    fn unknown_preset_names_are_refused() {
        assert!(preset_files("off").is_some());
        assert!(preset_files("sharpen").is_some());
        for name in ["", "Anime4K", "fsr ", "max", "libplacebo"] {
            assert!(preset_files(name).is_none(), "{name:?} must be refused");
        }
        assert!(preset_value(Path::new("C:/nonexistent"), "nonsense").is_err());
    }

    #[test]
    fn a_wrong_file_on_disk_is_written_again() {
        let dir = std::env::temp_dir().join(format!(
            "gp-shaders-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let folder = ensure_shaders(&dir).expect("written");
        let cas = folder.join("CAS.glsl");
        assert!(cas.is_file(), "the file exists after the first write");
        std::fs::write(&cas, "not the shader").expect("tampered copy");
        let _ = ensure_shaders(&dir).expect("written again");
        let bytes = std::fs::read(&cas).expect("read back");
        assert_eq!(hex_digest(&bytes), CAS[0].sha256, "a changed file is replaced");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the shipped engine makes of a `glsl-shaders` value: its own list.
    fn engine_entries(value: &str) -> Vec<String> {
        use std::ffi::{c_char, c_int, c_void, CStr, CString};
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryW(name: *const u16) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        #[repr(C)]
        struct Node {
            data: *mut c_void,
            format: c_int,
        }
        #[repr(C)]
        struct NodeList {
            num: c_int,
            values: *mut Node,
        }
        const FORMAT_NODE: c_int = 6;
        const FORMAT_NODE_ARRAY: c_int = 7;

        let dll: Vec<u16> = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("lib")
            .join("libmpv-2.dll")
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: the signatures are those of mpv's client.h. The handle is
        // never initialised and stays alive until the list has been copied.
        unsafe {
            let module = LoadLibraryW(dll.as_ptr());
            assert!(!module.is_null(), "libmpv-2.dll loads");
            let find = |name: &CStr| {
                let address = GetProcAddress(module, name.as_ptr());
                assert!(!address.is_null(), "{name:?} is in libmpv-2.dll");
                address
            };
            let create: extern "C" fn() -> *mut c_void = std::mem::transmute(find(c"mpv_create"));
            let set: extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int =
                std::mem::transmute(find(c"mpv_set_option_string"));
            let initialize: extern "C" fn(*mut c_void) -> c_int =
                std::mem::transmute(find(c"mpv_initialize"));
            let get: extern "C" fn(*mut c_void, *const c_char, c_int, *mut Node) -> c_int =
                std::mem::transmute(find(c"mpv_get_property"));
            let destroy: extern "C" fn(*mut c_void) =
                std::mem::transmute(find(c"mpv_terminate_destroy"));

            let mpv = create();
            assert!(!mpv.is_null());
            let value = CString::new(value).unwrap();
            assert!(set(mpv, c"glsl-shaders".as_ptr(), value.as_ptr()) >= 0);
            assert!(initialize(mpv) >= 0);
            let mut node = Node { data: std::ptr::null_mut(), format: 0 };
            assert!(get(mpv, c"glsl-shaders".as_ptr(), FORMAT_NODE, &mut node) >= 0);
            assert_eq!(node.format, FORMAT_NODE_ARRAY);
            let list = &*(node.data as *const NodeList);
            let entries = (0..list.num as usize)
                .map(|i| CStr::from_ptr((*list.values.add(i)).data as *const c_char).to_string_lossy().into_owned())
                .collect();
            destroy(mpv);
            entries
        }
    }

    #[test]
    fn the_engine_gets_every_shader_of_a_preset_as_a_file_of_its_own() {
        let dir = std::env::temp_dir().join(format!("gp-shaders-J\u{fc}rgen M\u{fc}ller, 1-{}", std::process::id()));
        for (preset, count) in [("sharpen", 1), ("fsr", 1), ("anime4k", 6)] {
            let entries = engine_entries(&preset_value(&dir, preset).expect("a value"));
            assert_eq!(entries.len(), count, "{preset}: {entries:?}");
            for entry in &entries {
                assert!(Path::new(entry).is_file(), "{preset}: {entry} is no file");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_off_preset_sends_no_shader() {
        let dir = std::env::temp_dir().join("gp-shaders-off");
        assert_eq!(preset_value(&dir, "off").unwrap(), "");
        assert!(!dir.exists(), "off writes nothing");
    }
}
