use crate::browse::{browse_error, extended_path};
use crate::interop::with_transfer_data;
use crate::operations::Target;
use crate::shell::{self, Bitmap, ShellImage, ShellLocation, Sta, owned_name, wide};
use crate::{Browser, Error, Request};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_NO_ASSOCIATION, ERROR_NOT_FOUND, HWND, S_FALSE, S_OK};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, GetBinaryTypeW, GetDriveTypeW,
};
use windows::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE, SCS_32BIT_BINARY, SCS_64BIT_BINARY,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, SW_SHOWNORMAL};
use windows::core::{PCWSTR, PWSTR};

const CHOICE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub struct OpenChoices {
    pub extension: Option<OsString>,
    pub default_app: Option<DefaultApp>,
    pub applications: Vec<OpenChoice>,
}

#[derive(Debug)]
pub struct DefaultApp {
    pub prog_id: OsString,
    pub display_name: Option<String>,
    pub application_id: Option<OsString>,
    pub executable: Option<PathBuf>,
}

#[derive(Debug)]
pub struct OpenChoice {
    pub display_name: String,
    pub recommended: bool,
    pub is_default: bool,
    pub icon: Option<AppIcon>,
    pub token: OpenWithToken,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct AppIcon {
    resource: OsString,
    index: i32,
}

#[derive(Debug)]
pub struct OpenWithToken {
    session: u64,
    listed_at: Instant,
    file: Target,
    handler: HandlerKey,
}

impl OpenWithToken {
    pub fn handler_name(&self) -> Option<&str> {
        self.handler.name.as_deref()?.to_str()
    }
}

#[derive(Debug)]
pub struct OpenProgram {
    pub display_name: String,
    pub icon: AppIcon,
    pub token: OpenProgramToken,
}

#[derive(Debug)]
pub struct OpenProgramToken {
    session: u64,
    listed_at: Instant,
    program: Target,
    canonical: PathBuf,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct HandlerKey {
    name: Option<OsString>,
    title: String,
    icon: Option<AppIcon>,
}

impl Browser {
    pub fn list_open_with(&self, file: Target) -> Result<Request<OpenChoices>, Error> {
        let session = self.session;
        self.submit("list_open_with", move |cancel| {
            let _sta = Sta::enter()?;
            let path = checked_file(&file)?;
            let extension = extension_of(&path);
            let mut applications = Vec::new();
            let default_app = if let Some(extension) = &extension {
                let default_app = query_default_for(extension)?;
                let mut seen = HashSet::new();
                let listed_at = Instant::now();
                for handler in associated_handlers(extension, cancel)? {
                    let Some(key) = handler_key(&handler) else {
                        continue;
                    };
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    let recommended = unsafe { handler.IsRecommended() } == S_OK;
                    let is_default = default_app
                        .as_ref()
                        .is_some_and(|app| is_default_handler(app, &key));
                    applications.push(OpenChoice {
                        display_name: key.title.clone(),
                        recommended,
                        is_default,
                        icon: key.icon.clone(),
                        token: OpenWithToken {
                            session,
                            listed_at,
                            file: file.clone(),
                            handler: key,
                        },
                    });
                }
                if applications.iter().filter(|app| app.is_default).count() > 1 {
                    for app in &mut applications {
                        app.is_default = false;
                    }
                }
                applications.sort_by_cached_key(|item| {
                    (
                        !item.is_default,
                        !item.recommended,
                        item.display_name.to_lowercase(),
                    )
                });
                default_app
            } else {
                None
            };
            Ok(OpenChoices {
                extension,
                default_app,
                applications,
            })
        })
    }

    pub fn query_default_app(&self, file: Target) -> Result<Request<Option<DefaultApp>>, Error> {
        self.submit("query_default_app", move |_| {
            let _sta = Sta::enter()?;
            extension_of(&checked_file(&file)?)
                .map_or(Ok(None), |extension| query_default_for(&extension))
        })
    }

    pub fn open_default_file(&self, file: Target) -> Result<Request<()>, Error> {
        self.submit_launch("open_default_file", move |cancel| {
            let _sta = Sta::enter()?;
            let path = checked_file(&file)?;
            let extension = extension_of(&path).ok_or(Error::NoFileAssociation)?;
            if query_default_for(&extension)?.is_none() {
                return Err(Error::NoFileAssociation);
            }
            check_cancel(cancel)?;
            let path = checked_file(&file)?;
            shell::invoke_native(&ShellLocation::Path(path), shell::NativeVerb::Open, None)
        })
    }

    pub fn open_with_choice(&self, choice: OpenWithToken) -> Result<Request<()>, Error> {
        let session = self.session;
        validate_token(session, choice.session, choice.listed_at)?;
        self.submit_launch("open_with_choice", move |cancel| {
            validate_token(session, choice.session, choice.listed_at)?;
            let _sta = Sta::enter()?;
            let path = checked_file(&choice.file)?;
            let extension = extension_of(&path).ok_or(Error::StaleReference)?;
            let handler = associated_handlers(&extension, cancel)?
                .into_iter()
                .find(|handler| handler_key(handler).as_ref() == Some(&choice.handler))
                .ok_or(Error::StaleReference)?;
            check_cancel(cancel)?;
            let path = checked_file(&choice.file)?;
            with_transfer_data(&[ShellLocation::Path(path)], |data| {
                check_cancel(cancel)?;
                unsafe { handler.Invoke(data) }.map_err(browse_error)
            })
        })
    }

    pub fn open_with_package(&self, file: Target, id: String) -> Result<Request<()>, Error> {
        use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
        use windows::core::{HSTRING, w};
        if !id.split_once('!').is_some_and(|(package, app)| {
            id.len() <= 128 && package.contains('_') && !app.is_empty()
                && [package, app].iter().all(|part| part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
        }) {
            return Err(Error::InvalidInput);
        }
        self.submit_launch("open_with_package", move |cancel| {
            let _sta = Sta::enter()?;
            check_cancel(cancel)?;
            let item = shell::item_at(&ShellLocation::Path(checked_file(&file)?))?;
            let array: IShellItemArray = unsafe { SHCreateShellItemArrayFromShellItem(&item) }.map_err(browse_error)?;
            let manager: IApplicationActivationManager = unsafe {
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
            }.map_err(browse_error)?;
            check_cancel(cancel)?;
            checked_file(&file)?;
            let pid = unsafe { manager.ActivateForFile(&HSTRING::from(id), &array, w!("open")) }.map_err(browse_error)?;
            if pid == 0 { return Err(Error::OutcomeUnknown); }
            Ok(())
        })
    }

    pub fn inspect_open_program(&self, program: Target) -> Result<Request<OpenProgram>, Error> {
        let session = self.session;
        self.submit("inspect_open_program", move |_| {
            let canonical = checked_program(&program)?;
            let display_name = canonical
                .file_name()
                .ok_or(Error::InvalidInput)?
                .to_string_lossy()
                .into_owned();
            let icon = AppIcon {
                resource: canonical.clone().into_os_string(),
                index: 0,
            };
            Ok(OpenProgram {
                display_name,
                icon,
                token: OpenProgramToken {
                    session,
                    listed_at: Instant::now(),
                    program,
                    canonical,
                },
            })
        })
    }

    pub fn open_with_program(
        &self,
        file: Target,
        program: OpenProgramToken,
    ) -> Result<Request<u32>, Error> {
        let session = self.session;
        validate_token(session, program.session, program.listed_at)?;
        self.submit_launch("open_with_program", move |cancel| {
            validate_token(session, program.session, program.listed_at)?;
            let executable = checked_program(&program.program)?;
            if executable != program.canonical {
                return Err(Error::StaleReference);
            }
            check_cancel(cancel)?;
            let path = checked_file(&file)?;
            let child = Command::new(&executable)
                .arg(path)
                .current_dir(executable.parent().ok_or(Error::InvalidInput)?)
                .spawn()?;
            Ok(child.id())
        })
    }

    pub fn open_app_icon(&self, icon: AppIcon, edge: u16) -> Result<Request<ShellImage>, Error> {
        if !(16..=256).contains(&edge) {
            return Err(Error::InvalidInput);
        }
        self.submit("open_app_icon", move |_| {
            let _sta = Sta::enter()?;
            extract_icon(&icon, edge)
        })
    }
}

pub fn open_default_apps_settings(owner: Option<HWND>) -> Result<(), Error> {
    let _sta = Sta::enter()?;
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner.unwrap_or_default(),
        lpVerb: windows::core::w!("open"),
        lpFile: windows::core::w!("ms-settings:defaultapps"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut request) }.map_err(browse_error)
}

fn checked_file(target: &Target) -> Result<PathBuf, Error> {
    let path = target.check()?;
    if std::fs::symlink_metadata(extended_path(&path))?.is_dir() {
        return Err(Error::InvalidInput);
    }
    Ok(path)
}

fn checked_program(target: &Target) -> Result<PathBuf, Error> {
    let selected = checked_file(target)?;
    if !selected
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return Err(Error::Unsupported);
    }
    if std::fs::symlink_metadata(extended_path(&selected))?.file_attributes()
        & FILE_ATTRIBUTE_REPARSE_POINT.0
        != 0
    {
        return Err(Error::Unsupported);
    }
    let path = std::fs::canonicalize(extended_path(&selected))?;
    let drive = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err(Error::Unsupported),
        },
        _ => return Err(Error::InvalidInput),
    };
    let root = wide(OsStr::new(&format!("{}:\\", char::from(drive))));
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    if !matches!(
        kind,
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    ) {
        return Err(Error::Unsupported);
    }
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return Err(Error::Unsupported);
    }
    let mut binary = 0;
    unsafe { GetBinaryTypeW(PCWSTR(wide(path.as_os_str()).as_ptr()), &mut binary) }
        .map_err(browse_error)?;
    if !matches!(binary, SCS_32BIT_BINARY | SCS_64BIT_BINARY) {
        return Err(Error::Unsupported);
    }
    Ok(path)
}

fn extension_of(path: &Path) -> Option<OsString> {
    let mut result = OsString::from(".");
    let extension = path.extension()?.to_str()?;
    if extension.is_empty() || extension.len() > 255 {
        return None;
    }
    result.push(extension);
    Some(result)
}

fn no_association(error: &windows::core::Error) -> bool {
    matches!(error.code(), code if code == ERROR_NO_ASSOCIATION.to_hresult() || code == ERROR_NOT_FOUND.to_hresult())
}

fn query_default_for(extension: &OsStr) -> Result<Option<DefaultApp>, Error> {
    let extension = wide(extension);
    let Some(prog_id) = association_string(&extension, ASSOCSTR_PROGID)? else {
        return Ok(None);
    };
    Ok(Some(DefaultApp {
        prog_id,
        display_name: association_string(&extension, ASSOCSTR_FRIENDLYAPPNAME)
            .ok()
            .flatten()
            .map(|value| value.to_string_lossy().into_owned()),
        application_id: association_string(&extension, ASSOCSTR_APPID)
            .ok()
            .flatten(),
        executable: association_string(&extension, ASSOCSTR_EXECUTABLE)
            .ok()
            .flatten()
            .map(PathBuf::from),
    }))
}

fn association_string(extension: &[u16], kind: ASSOCSTR) -> Result<Option<OsString>, Error> {
    use std::os::windows::ffi::OsStringExt;
    let mut size = 0;
    let input = PCWSTR(extension.as_ptr());
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            kind,
            input,
            PCWSTR::null(),
            None,
            &mut size,
        )
    };
    if let Err(error) = result.ok() {
        return if no_association(&error) {
            Ok(None)
        } else {
            Err(browse_error(error))
        };
    }
    if size == 0 {
        return Ok(None);
    }
    if size > 32_768 {
        return Err(Error::InvalidRecord);
    }
    let mut text = vec![0; size as usize];
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            kind,
            input,
            PCWSTR::null(),
            Some(PWSTR(text.as_mut_ptr())),
            &mut size,
        )
    };
    if let Err(error) = result.ok() {
        return if no_association(&error) {
            Ok(None)
        } else {
            Err(browse_error(error))
        };
    }
    if result != S_OK {
        return Err(Error::InvalidRecord);
    }
    let end = text
        .iter()
        .position(|unit| *unit == 0)
        .ok_or(Error::InvalidRecord)?;
    Ok((end != 0).then(|| OsString::from_wide(&text[..end])))
}

fn associated_handlers(
    extension: &OsStr,
    cancel: &AtomicBool,
) -> Result<Vec<IAssocHandler>, Error> {
    let extension = wide(extension);
    let handlers =
        match unsafe { SHAssocEnumHandlers(PCWSTR(extension.as_ptr()), ASSOC_FILTER_NONE) } {
            Ok(handlers) => handlers,
            Err(error) if no_association(&error) => return Ok(Vec::new()),
            Err(error) => return Err(browse_error(error)),
        };
    let mut result = Vec::new();
    loop {
        check_cancel(cancel)?;
        let mut fetched = 0;
        let mut slot = [None];
        unsafe { handlers.Next(&mut slot, Some(&mut fetched)) }.map_err(browse_error)?;
        if fetched == 0 {
            return Ok(result);
        }
        let [Some(handler)] = slot else {
            return Err(Error::InvalidRecord);
        };
        if result.len() >= 4096 {
            return Err(Error::Busy);
        }
        result.push(handler);
    }
}

fn handler_key(handler: &IAssocHandler) -> Option<HandlerKey> {
    let name = unsafe { handler.GetName() }
        .ok()
        .and_then(|name| owned_name(name).ok());
    let mut resource = PWSTR::null();
    let mut index = 0;
    let icon = if unsafe { handler.GetIconLocation(&mut resource, &mut index) }.is_ok() {
        owned_name(resource)
            .ok()
            .map(|resource| AppIcon { resource, index })
    } else {
        None
    };
    let title = unsafe { handler.GetUIName() }
        .ok()
        .and_then(|title| owned_name(title).ok())
        .filter(|title| !title.is_empty())
        .or_else(|| {
            name.as_deref()
                .and_then(|name| Path::new(name).file_name())
                .map(OsStr::to_owned)
        })?
        .to_string_lossy()
        .into_owned();
    if name.is_none() && icon.is_none() {
        return None;
    }
    Some(HandlerKey { name, title, icon })
}

fn is_default_handler(default: &DefaultApp, handler: &HandlerKey) -> bool {
    let Some(name) = &handler.name else {
        return false;
    };
    name.eq_ignore_ascii_case(&default.prog_id)
        || default
            .application_id
            .as_ref()
            .is_some_and(|app| name.eq_ignore_ascii_case(app))
        || default
            .executable
            .as_ref()
            .is_some_and(|path| name.eq_ignore_ascii_case(path.as_os_str()))
}

fn extract_icon(icon: &AppIcon, edge: u16) -> Result<ShellImage, Error> {
    let mut handle = HICON::default();
    let result = unsafe {
        SHDefExtractIconW(
            PCWSTR(wide(&icon.resource).as_ptr()),
            icon.index,
            0,
            Some(&mut handle),
            None,
            u32::from(edge),
        )
    };
    let handle = OwnedIcon(handle);
    if result == S_FALSE || handle.0.is_invalid() {
        return Err(Error::NotFound);
    }
    result.ok().map_err(browse_error)?;
    let mut info = Default::default();
    unsafe { GetIconInfo(handle.0, &mut info) }.map_err(browse_error)?;
    let _mask = Bitmap(info.hbmMask);
    let image = Bitmap(info.hbmColor);
    image.pixels()
}

struct OwnedIcon(HICON);
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DestroyIcon(self.0) };
        }
    }
}

fn validate_token(expected: u64, actual: u64, listed_at: Instant) -> Result<(), Error> {
    if expected != actual || listed_at.elapsed() > CHOICE_TTL {
        return Err(Error::StaleReference);
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    Ok(())
}
