//! Registration of the file association and the thumbnail handler.
//!
//! Two scopes:
//!
//! - [`Scope::User`] (`HKEY_CURRENT_USER`, no administrator rights): the
//!   file associations ([`FILE_TYPES`]: glTF, FBX, USD, MagicaVoxel, PLY, Gaussian splats), "Open with", and the entry in
//!   Settings → Default apps.
//! - [`Scope::Machine`] (`HKEY_LOCAL_MACHINE`, administrator): the same, plus
//!   the Explorer thumbnail handler. Explorer runs thumbnail handlers in an
//!   isolated process (`dllhost.exe`) that does not see COM classes registered
//!   under HKCU (it fails with `REGDB_E_CLASSNOTREG`), and Explorer ignores a
//!   per-user `DisableProcessIsolation`; both observed on Windows 11 23H2.
//!   So thumbnails need a machine-wide class registration.
//!
//! Values another program had set (the extension's default ProgID, an
//! existing thumbnail handler) are saved next to ours and restored by
//! [`unregister`].
//!
//! Windows does not let programs choose the default app for an extension:
//! when the user has picked one ("Open with → Always"), that choice wins
//! until they pick Model Viewer, e.g. on the page [`open_default_apps`]
//! opens. [`Status::defaults_elsewhere`] reports this.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_NONE, REG_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
    SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// A file type the viewer opens.
pub struct FileType {
    pub extension: &'static str,
    pub prog_id: &'static str,
    pub description: &'static str,
}

/// Every extension `mv_core` loads (`mv_core::FILE_EXTENSIONS`); a test
/// keeps the two lists in step.
pub const FILE_TYPES: [FileType; 11] = [
    FileType {
        extension: ".glb",
        prog_id: "ModelViewer.glb",
        description: "glTF binary model",
    },
    FileType {
        extension: ".gltf",
        prog_id: "ModelViewer.gltf",
        description: "glTF model",
    },
    FileType {
        extension: ".fbx",
        prog_id: "ModelViewer.fbx",
        description: "FBX model",
    },
    FileType {
        extension: ".usd",
        prog_id: "ModelViewer.usd",
        description: "USD model",
    },
    FileType {
        extension: ".usda",
        prog_id: "ModelViewer.usda",
        description: "USD text model",
    },
    FileType {
        extension: ".usdc",
        prog_id: "ModelViewer.usdc",
        description: "USD binary model",
    },
    FileType {
        extension: ".usdz",
        prog_id: "ModelViewer.usdz",
        description: "USDZ model",
    },
    FileType {
        extension: ".vox",
        prog_id: "ModelViewer.vox",
        description: "MagicaVoxel model",
    },
    FileType {
        extension: ".ply",
        prog_id: "ModelViewer.ply",
        description: "PLY model",
    },
    FileType {
        extension: ".splat",
        prog_id: "ModelViewer.splat",
        description: "Gaussian splats",
    },
    FileType {
        extension: ".spz",
        prog_id: "ModelViewer.spz",
        description: "Gaussian splats (SPZ)",
    },
];

/// Name shown in "Open with" and Settings → Default apps.
pub const APP_NAME: &str = "Model Viewer";

const CLASSES: &str = r"Software\Classes";
const APP_KEY: &str = r"Software\ModelViewer";
const CAPABILITIES: &str = r"Software\ModelViewer\Capabilities";
const REGISTERED_APPLICATIONS: &str = r"Software\RegisteredApplications";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved";
const FILE_EXTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
/// Shell extension point for `IThumbnailProvider` handlers.
const THUMBNAIL_HANDLER: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";
/// Value holding what another program had set before we took a key over.
const PREVIOUS: &str = "ModelViewer.Previous";
const HANDLER_NAME: &str = "Model Viewer thumbnail handler";

/// Where a registration goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The current user (HKCU): file association only.
    User,
    /// All users (HKLM, needs administrator rights): file association and
    /// Explorer thumbnails.
    Machine,
}

impl Scope {
    fn reg(self) -> Reg {
        match self {
            Scope::User => Reg {
                root: HKEY_CURRENT_USER,
                name: "HKCU",
            },
            Scope::Machine => Reg {
                root: HKEY_LOCAL_MACHINE,
                name: "HKLM",
            },
        }
    }
}

/// What is registered, as seen by the current user.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// Open command of the `.glb` ProgID registered for the current user.
    pub user_command: Option<String>,
    /// Open command of the `.glb` ProgID registered for all users.
    pub machine_command: Option<String>,
    /// A registration points at the given executable.
    pub this_exe: bool,
    /// The thumbnail DLL registered for all users, if any.
    pub thumbnail_dll: Option<PathBuf>,
    /// Extensions without our thumbnail handler for all users, while the DLL
    /// is registered: types added by a newer version until the
    /// administrator step runs again (or taken over by another program).
    pub thumbnails_missing: Vec<&'static str>,
    /// Extensions whose default app is another program. Double-clicking
    /// these files does not open the viewer until the user changes the
    /// default.
    pub defaults_elsewhere: Vec<OtherDefault>,
}

/// An extension whose default app is not Model Viewer.
#[derive(Debug, Clone)]
pub struct OtherDefault {
    pub extension: &'static str,
    pub prog_id: String,
    /// The ProgID is still registered. `false` when the extension's default
    /// names an app that was uninstalled: Windows then asks which app to use
    /// on double-click. (A stale "Always" choice is not reported: Windows
    /// skips it and uses the extension's default.)
    pub installed: bool,
}

impl Status {
    pub fn registered(&self) -> bool {
        self.user_command.is_some() || self.machine_command.is_some()
    }

    /// Thumbnails are registered for every model type and the DLL exists.
    pub fn thumbnails(&self) -> bool {
        self.thumbnail_dll.as_deref().is_some_and(Path::is_file)
            && self.thumbnails_missing.is_empty()
    }
}

/// The uninstall entry the Windows installer writes, under HKCU for a
/// just-me install and HKLM for all users (Inno Setup: `{AppId}_is1`; the
/// AppId is in `platform/windows/installer.iss`).
const INSTALLER_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{A6996741-020F-41AD-A27F-7EFEF650C439}_is1";

/// How the installer installed the copy in `dir`: [`Scope::User`] (just
/// me), [`Scope::Machine`] (all users), or `None` when it did not (a
/// development build, a copy from an old release zip, or another install).
pub fn installer_scope(dir: &Path) -> Option<Scope> {
    [Scope::User, Scope::Machine].into_iter().find(|scope| {
        scope
            .reg()
            .get(INSTALLER_KEY, Some("InstallLocation"))
            .is_some_and(|location| same_folder(Path::new(&location), dir))
    })
}

/// Paths of the same folder, ignoring case and a trailing separator.
fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Registers `exe` as the viewer for every [`FILE_TYPES`] extension. For
/// [`Scope::Machine`], also registers `dll` as their thumbnail handler.
/// Re-registering replaces an earlier registration in the same scope, e.g.
/// after moving the program.
pub fn register(scope: Scope, exe: &Path, dll: Option<&Path>) -> Result<(), String> {
    let reg = scope.reg();
    let thumbnails = match (scope, dll) {
        (Scope::Machine, Some(dll)) => Some(dll),
        (Scope::Machine, None) => return Err("the thumbnail DLL was not found".into()),
        (Scope::User, _) => None,
    };
    let command = open_command(exe);
    let exe_name = exe_name(exe)?;
    let clsid = clsid_string();
    let app = format!(r"{CLASSES}\Applications\{exe_name}");

    // A previous registration from a differently named executable.
    if let Some(old) = reg
        .get(APP_KEY, Some("ExeName"))
        .filter(|old| *old != exe_name)
    {
        reg.delete_tree(&format!(r"{CLASSES}\Applications\{old}"))?;
    }
    reg.set(APP_KEY, Some("ExeName"), &exe_name)?;

    for t in &FILE_TYPES {
        let prog = format!(r"{CLASSES}\{}", t.prog_id);
        reg.set(&prog, None, t.description)?;
        reg.set(&format!(r"{prog}\shell\open\command"), None, &command)?;
        // The app icon until Explorer has a thumbnail.
        reg.set(
            &format!(r"{prog}\DefaultIcon"),
            None,
            &format!("\"{}\",0", exe.display()),
        )?;

        let ext = format!(r"{CLASSES}\{}", t.extension);
        reg.claim(&ext, t.prog_id)?;
        reg.set_empty(&format!(r"{ext}\OpenWithProgids"), t.prog_id)?;
        let handler = format!(r"{ext}\ShellEx\{THUMBNAIL_HANDLER}");
        if thumbnails.is_some() {
            reg.claim(&handler, &clsid)?;
        } else {
            // From an earlier version that registered thumbnails per user.
            reg.release(&handler, &clsid)?;
        }

        reg.set(&format!(r"{app}\SupportedTypes"), Some(t.extension), "")?;
        reg.set(
            &format!(r"{CAPABILITIES}\FileAssociations"),
            Some(t.extension),
            t.prog_id,
        )?;
    }

    reg.set(&app, Some("FriendlyAppName"), APP_NAME)?;
    reg.set(&format!(r"{app}\shell\open\command"), None, &command)?;
    reg.set(CAPABILITIES, Some("ApplicationName"), APP_NAME)?;
    reg.set(
        CAPABILITIES,
        Some("ApplicationDescription"),
        "Viewer for glTF 3D models",
    )?;
    reg.set(REGISTERED_APPLICATIONS, Some(APP_NAME), CAPABILITIES)?;

    let class = format!(r"{CLASSES}\CLSID\{clsid}");
    match thumbnails {
        Some(dll) => {
            let server = format!(r"{class}\InprocServer32");
            reg.set(&class, None, HANDLER_NAME)?;
            reg.set(&server, None, &dll.display().to_string())?;
            reg.set(&server, Some("ThreadingModel"), "Apartment")?;
            reg.set(APPROVED, Some(&clsid), HANDLER_NAME)?;
        }
        None => {
            reg.delete_tree(&class)?;
            reg.delete_value(APPROVED, Some(&clsid))?;
        }
    }

    notify_shell();
    Ok(())
}

/// Removes everything [`register`] wrote in `scope` and restores what it
/// replaced.
pub fn unregister(scope: Scope) -> Result<(), String> {
    let reg = scope.reg();
    let clsid = clsid_string();
    for t in &FILE_TYPES {
        let ext = format!(r"{CLASSES}\{}", t.extension);
        reg.release(&ext, t.prog_id)?;
        reg.delete_value(&format!(r"{ext}\OpenWithProgids"), Some(t.prog_id))?;
        reg.release(&format!(r"{ext}\ShellEx\{THUMBNAIL_HANDLER}"), &clsid)?;
        reg.delete_if_empty(&format!(r"{ext}\OpenWithProgids"))?;
        reg.delete_if_empty(&format!(r"{ext}\ShellEx"))?;
        reg.delete_if_empty(&ext)?;
        reg.delete_tree(&format!(r"{CLASSES}\{}", t.prog_id))?;
    }
    if let Some(name) = reg.get(APP_KEY, Some("ExeName")) {
        reg.delete_tree(&format!(r"{CLASSES}\Applications\{name}"))?;
    }
    reg.delete_tree(&format!(r"{CLASSES}\CLSID\{clsid}"))?;
    reg.delete_value(APPROVED, Some(&clsid))?;
    reg.delete_value(REGISTERED_APPLICATIONS, Some(APP_NAME))?;
    reg.delete_tree(APP_KEY)?;
    notify_shell();
    Ok(())
}

/// Reads the current registration.
pub fn status(exe: &Path) -> Status {
    let (user, machine) = (Scope::User.reg(), Scope::Machine.reg());
    let command_key = format!(r"{CLASSES}\{}\shell\open\command", FILE_TYPES[0].prog_id);
    let user_command = user.get(&command_key, None);
    let machine_command = machine.get(&command_key, None);
    let ours = open_command(exe);
    let this_exe = [&user_command, &machine_command]
        .iter()
        .any(|c| c.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&ours)));
    let thumbnail_dll = machine
        .get(
            &format!(r"{CLASSES}\CLSID\{}\InprocServer32", clsid_string()),
            None,
        )
        .map(PathBuf::from);
    let clsid = clsid_string();
    let thumbnails_missing = if thumbnail_dll.is_some() {
        FILE_TYPES
            .iter()
            .filter(|t| {
                let handler = format!(r"{CLASSES}\{}\ShellEx\{THUMBNAIL_HANDLER}", t.extension);
                !machine
                    .get(&handler, None)
                    .is_some_and(|h| h.eq_ignore_ascii_case(&clsid))
            })
            .map(|t| t.extension)
            .collect()
    } else {
        Vec::new()
    };

    let exe_names: Vec<String> = [&user, &machine]
        .iter()
        .filter_map(|r| r.get(APP_KEY, Some("ExeName")))
        .collect();
    let is_ours = |prog_id: &str, t: &FileType| {
        prog_id.eq_ignore_ascii_case(t.prog_id)
            || exe_names
                .iter()
                .any(|n| prog_id.eq_ignore_ascii_case(&format!(r"Applications\{n}")))
    };
    let mut defaults_elsewhere = Vec::new();
    if user_command.is_some() || machine_command.is_some() {
        for t in &FILE_TYPES {
            // The user's choice wins over the extension's default ProgID,
            // and a per-user default over the machine-wide one. A choice
            // whose app was uninstalled (its ProgID is gone) is ignored:
            // Windows then opens the file with the extension's default
            // (observed on Windows 11 23H2 with a removed Store app).
            let ext = format!(r"{CLASSES}\{}", t.extension);
            let effective = user_choice(t.extension)
                .filter(|p| class_exists(p))
                .or_else(|| user.get(&ext, None))
                .or_else(|| machine.get(&ext, None));
            if let Some(p) = effective.filter(|p| !is_ours(p, t)) {
                defaults_elsewhere.push(OtherDefault {
                    extension: t.extension,
                    installed: class_exists(&p),
                    prog_id: p,
                });
            }
        }
    }
    Status {
        user_command,
        machine_command,
        this_exe,
        thumbnail_dll,
        thumbnails_missing,
        defaults_elsewhere,
    }
}

/// Opens Settings → Default apps on Model Viewer's page, where the user can
/// make it the default for the model file types.
pub fn open_default_apps() -> Result<(), String> {
    let uri = HSTRING::from("ms-settings:defaultapps?registeredAppUser=Model%20Viewer");
    let result = unsafe { ShellExecuteW(None, w!("open"), &uri, None, None, SW_SHOWNORMAL) };
    // ShellExecute returns a value above 32 on success.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err("could not open Settings > Default apps".into())
    }
}

/// Runs `exe args` as administrator (Windows shows its consent prompt) and
/// waits for it; returns its exit code.
pub fn run_elevated(exe: &Path, args: &str) -> Result<u32, String> {
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
            "cancelled".into()
        } else {
            e.message()
        });
    }
    if info.hProcess.is_invalid() {
        return Err("the elevated process did not start".into());
    }
    let mut code = 1u32;
    unsafe {
        let waited = WaitForSingleObject(info.hProcess, INFINITE);
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || got.is_err() {
            return Err("lost track of the elevated process".into());
        }
    }
    Ok(code)
}

/// The ProgID of the user's "Open with → Always" choice for `extension`.
fn user_choice(extension: &str) -> Option<String> {
    let user = Scope::User.reg();
    let base = format!(r"{FILE_EXTS}\{extension}");
    // Windows 11 24H2 and later keep the choice in `UserChoiceLatest`.
    user.get(&format!(r"{base}\UserChoiceLatest\ProgId"), Some("ProgId"))
        .or_else(|| user.get(&format!(r"{base}\UserChoice"), Some("ProgId")))
}

/// `prog_id` has a key under HKEY_CLASSES_ROOT (user and machine merged).
fn class_exists(prog_id: &str) -> bool {
    let mut handle = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            &wide(prog_id),
            None,
            KEY_READ,
            &mut handle,
        )
    } == ERROR_SUCCESS;
    if ok {
        unsafe {
            let _ = RegCloseKey(handle);
        }
    }
    ok
}

fn open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

fn exe_name(exe: &Path) -> Result<String, String> {
    exe.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: not a file name", exe.display()))
}

/// The thumbnail handler's CLSID in registry form, e.g.
/// `{6ACE45E0-837A-43A9-AA4B-58BF7BF3E323}`.
pub fn clsid_string() -> String {
    let v = crate::CLSID_THUMBNAIL_PROVIDER;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        v >> 96,
        (v >> 80) & 0xFFFF,
        (v >> 64) & 0xFFFF,
        (v >> 48) & 0xFFFF,
        v & 0xFFFF_FFFF_FFFF
    )
}

fn notify_shell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn wide(s: &str) -> HSTRING {
    HSTRING::from(s)
}

fn name_ptr(name: &Option<HSTRING>) -> PCWSTR {
    name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()))
}

/// Registry helpers for one root key.
struct Reg {
    root: HKEY,
    name: &'static str,
}

impl Reg {
    fn check(&self, code: WIN32_ERROR, what: &str, key: &str) -> Result<(), String> {
        if code == ERROR_SUCCESS {
            return Ok(());
        }
        let mut message = format!(
            "{what} {}\\{key}: {}",
            self.name,
            windows::core::Error::from(code.to_hresult()).message()
        );
        if self.root == HKEY_LOCAL_MACHINE {
            message.push_str(" (registering for all users needs administrator rights)");
        }
        Err(message)
    }

    fn set(&self, key: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let name = name.map(wide);
        let code = unsafe {
            RegSetKeyValueW(
                self.root,
                &wide(key),
                name_ptr(&name),
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        };
        self.check(code, "cannot write", key)
    }

    fn set_empty(&self, key: &str, name: &str) -> Result<(), String> {
        let name = Some(wide(name));
        let code =
            unsafe { RegSetKeyValueW(self.root, &wide(key), name_ptr(&name), REG_NONE.0, None, 0) };
        self.check(code, "cannot write", key)
    }

    fn get(&self, key: &str, name: Option<&str>) -> Option<String> {
        let key_w = wide(key);
        let name = name.map(wide);
        let mut len = 0u32;
        let code = unsafe {
            RegGetValueW(
                self.root,
                &key_w,
                name_ptr(&name),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut len),
            )
        };
        if code != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
        len = (buf.len() * 2) as u32;
        let code = unsafe {
            RegGetValueW(
                self.root,
                &key_w,
                name_ptr(&name),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if code != ERROR_SUCCESS {
            return None;
        }
        let chars = &buf[..(len as usize / 2).min(buf.len())];
        let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
        Some(String::from_utf16_lossy(&chars[..end]))
    }

    fn delete_value(&self, key: &str, name: Option<&str>) -> Result<(), String> {
        let name = name.map(wide);
        let code = unsafe { RegDeleteKeyValueW(self.root, &wide(key), name_ptr(&name)) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        self.check(code, "cannot delete a value of", key)
    }

    fn delete_tree(&self, key: &str) -> Result<(), String> {
        let code = unsafe { RegDeleteTreeW(self.root, &wide(key)) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        self.check(code, "cannot delete", key)
    }

    /// Deletes `key` if it has no values and no subkeys.
    fn delete_if_empty(&self, key: &str) -> Result<(), String> {
        let mut handle = HKEY::default();
        let key_w = wide(key);
        if unsafe { RegOpenKeyExW(self.root, &key_w, None, KEY_READ, &mut handle) } != ERROR_SUCCESS
        {
            return Ok(());
        }
        let (mut subkeys, mut values) = (0u32, 0u32);
        let code = unsafe {
            RegQueryInfoKeyW(
                handle,
                None,
                None,
                None,
                Some(&mut subkeys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        };
        unsafe {
            let _ = RegCloseKey(handle);
        }
        if code == ERROR_SUCCESS && subkeys == 0 && values == 0 {
            let code = unsafe { RegDeleteKeyW(self.root, &key_w) };
            if code != ERROR_FILE_NOT_FOUND {
                return self.check(code, "cannot delete", key);
            }
        }
        Ok(())
    }

    /// Sets the default value of `key` to `value`, first saving a different
    /// value another program had set.
    fn claim(&self, key: &str, value: &str) -> Result<(), String> {
        if let Some(current) = self.get(key, None).filter(|c| !c.is_empty() && c != value)
            && self.get(key, Some(PREVIOUS)).is_none()
        {
            self.set(key, Some(PREVIOUS), &current)?;
        }
        self.set(key, None, value)
    }

    /// Undoes [`Reg::claim`]: if the default value of `key` is still
    /// `value`, restores the saved value, or removes the key's default when
    /// nothing was saved (and a `ShellEx` handler key entirely).
    fn release(&self, key: &str, value: &str) -> Result<(), String> {
        let previous = self.get(key, Some(PREVIOUS));
        if self.get(key, None).as_deref() == Some(value) {
            match &previous {
                Some(p) => self.set(key, None, p)?,
                None if key.contains(r"\ShellEx\") => return self.delete_tree(key),
                None => self.delete_value(key, None)?,
            }
        }
        if previous.is_some() {
            self.delete_value(key, Some(PREVIOUS))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_types_match_the_loader() {
        let registered: Vec<&str> = FILE_TYPES
            .iter()
            .map(|t| t.extension.trim_start_matches('.'))
            .collect();
        assert_eq!(registered, mv_core::FILE_EXTENSIONS);
    }

    #[test]
    fn same_folder_ignores_case_and_trailing_separator() {
        let dir = std::env::temp_dir();
        let upper = PathBuf::from(format!("{}\\", dir.to_string_lossy().to_uppercase()));
        assert!(super::same_folder(&upper, &dir));
        assert!(!super::same_folder(&dir.join("other"), &dir));
    }

    #[test]
    fn clsid_format() {
        let s = clsid_string();
        assert_eq!(s.len(), 38);
        assert!(s.starts_with('{') && s.ends_with('}'));
        assert_eq!(s.matches('-').count(), 4);
        assert_eq!(
            u128::from_str_radix(&s[1..37].replace('-', ""), 16).unwrap(),
            crate::CLSID_THUMBNAIL_PROVIDER
        );
    }

    /// claim/release on a scratch key: a value another program set is kept
    /// and restored; empty keys are cleaned up.
    #[test]
    fn claim_and_release_restore_the_previous_value() {
        let reg = Scope::User.reg();
        let root = r"Software\ModelViewer-test";
        let key = r"Software\ModelViewer-test\claim";
        let _ = reg.delete_tree(root);
        reg.set(key, None, "other.app").unwrap();
        reg.claim(key, "ours").unwrap();
        assert_eq!(reg.get(key, None).as_deref(), Some("ours"));
        assert_eq!(reg.get(key, Some(PREVIOUS)).as_deref(), Some("other.app"));
        // Claiming again keeps the original saved value.
        reg.claim(key, "ours").unwrap();
        assert_eq!(reg.get(key, Some(PREVIOUS)).as_deref(), Some("other.app"));
        reg.release(key, "ours").unwrap();
        assert_eq!(reg.get(key, None).as_deref(), Some("other.app"));
        assert_eq!(reg.get(key, Some(PREVIOUS)), None);

        // Nothing saved: the default value goes away, then the empty key.
        let fresh = r"Software\ModelViewer-test\fresh";
        reg.claim(fresh, "ours").unwrap();
        reg.release(fresh, "ours").unwrap();
        assert_eq!(reg.get(fresh, None), None);
        reg.delete_if_empty(fresh).unwrap();
        reg.delete_if_empty(key).unwrap(); // has a value: kept
        assert!(reg.get(key, None).is_some());
        reg.delete_tree(root).unwrap();
    }
}
