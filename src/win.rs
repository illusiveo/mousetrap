use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

type Handle = *mut c_void;

const INVALID: Handle = usize::MAX as Handle;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

#[repr(C)]
struct Overlapped {
    internal: [usize; 2],
    offset: u64,
    event: Handle,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        how: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn DeviceIoControl(
        device: Handle,
        code: u32,
        input: *const c_void,
        input_len: u32,
        output: *mut c_void,
        output_len: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        file: Handle,
        overlapped: *const Overlapped,
        done: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *const Overlapped) -> i32;
    fn GetLastError() -> u32;
    fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *const u8;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> Handle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn QueryFullProcessImageNameW(p: Handle, flags: u32, out: *mut u16, len: *mut u32) -> i32;
    fn GetLocalTime(time: *mut [u16; 8]);
    fn GetStdHandle(which: u32) -> Handle;
    fn GetConsoleMode(handle: Handle, mode: *mut u32) -> i32;
    fn SetConsoleMode(handle: Handle, mode: u32) -> i32;
    fn SetConsoleOutputCP(code_page: u32) -> i32;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, out: *mut c_void, len: u32, needed: *mut u32) -> i32;
    fn NtQueryInformationThread(
        thread: Handle,
        class: u32,
        out: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
    fn NtSuspendProcess(process: Handle) -> i32;
    fn NtResumeProcess(process: Handle) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Handle, out: *mut *mut u16) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(memory: *mut c_void);
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(owner: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
}

struct Owned(Handle);

impl Owned {
    fn new(handle: Handle) -> Option<Owned> {
        (!handle.is_null() && handle != INVALID).then_some(Owned(handle))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

static STOP: AtomicBool = AtomicBool::new(false);
static CLEAN: AtomicBool = AtomicBool::new(false);

extern "system" fn on_ctrl(kind: u32) -> i32 {
    const CTRL_BREAK: u32 = 1;
    STOP.store(true, Ordering::Relaxed);
    if kind > CTRL_BREAK {
        // The window is being closed and Windows ends us when this returns.
        for _ in 0..40 {
            if CLEAN.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    1
}

pub fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub fn cleaned_up() {
    CLEAN.store(true, Ordering::Relaxed);
}

/// Returns whether the console can show colours.
pub fn setup_console() -> bool {
    unsafe {
        SetConsoleCtrlHandler(on_ctrl, 1);
        let stdout = GetStdHandle(-11i32 as u32);
        let mut mode = 0;
        if GetConsoleMode(stdout, &mut mode) == 0 {
            return false;
        }
        SetConsoleOutputCP(65001);
        SetConsoleMode(stdout, mode | 4) != 0
    }
}

pub fn clock() -> String {
    let mut t = [0u16; 8];
    unsafe { GetLocalTime(&mut t) };
    let [year, month, _, day, hour, minute, second, _] = t;
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

fn known_folder(id: Guid) -> Option<PathBuf> {
    let mut text = null_mut();
    unsafe {
        let result = SHGetKnownFolderPath(&id, 0, null_mut(), &mut text);
        let path = (result == 0).then(|| {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, len)).into()
        });
        CoTaskMemFree(text.cast());
        path
    }
}

pub fn documents() -> Option<PathBuf> {
    known_folder(Guid(
        0xFDD39AD0,
        0x238F,
        0x46AF,
        [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
    ))
}

pub fn appdata() -> Option<PathBuf> {
    known_folder(Guid(
        0x3EB685DB,
        0x65F9,
        0x4CF6,
        [0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D],
    ))
}

/// Keeps Windows Search from opening the file to index it.
pub fn dont_index(path: &Path) {
    const NOT_CONTENT_INDEXED: u32 = 0x2000;
    unsafe { SetFileAttributesW(wide(path).as_ptr(), NOT_CONTENT_INDEXED) };
}

/// A file under watch. Windows calls this an oplock: it's meant for programs
/// that want to finish something before anybody else gets to a file, so
/// whoever opens the file has to wait until the guard is dropped.
pub struct Guard {
    file: Owned,
    event: Owned,
    overlapped: Box<Overlapped>,
    answer: Box<[u32; 6]>,
    done: bool,
}

impl Guard {
    /// None while somebody else has the file open.
    pub fn new(path: &Path) -> Option<Guard> {
        const READ_ATTRIBUTES: u32 = 0x80;
        const SHARE_ALL: u32 = 7;
        const OPEN_EXISTING: u32 = 3;
        const OVERLAPPED: u32 = 0x4000_0000;
        const REQUEST_OPLOCK: u32 = 0x9_0240;
        const PENDING: u32 = 997;
        unsafe {
            let event = Owned::new(CreateEventW(null(), 1, 0, null()))?;
            let file = Owned::new(CreateFileW(
                wide(path).as_ptr(),
                READ_ATTRIBUTES,
                SHARE_ALL,
                null(),
                OPEN_EXISTING,
                OVERLAPPED,
                null_mut(),
            ))?;
            let mut guard = Guard {
                overlapped: Box::new(Overlapped {
                    internal: [0; 2],
                    offset: 0,
                    event: event.0,
                }),
                answer: Box::new([0; 6]),
                file,
                event,
                done: true,
            };
            // version 1, 12 bytes long, everything there is to ask for, "request"
            let input = [1u32 | 12 << 16, 7, 1];
            let ok = DeviceIoControl(
                guard.file.0,
                REQUEST_OPLOCK,
                input.as_ptr().cast(),
                12,
                guard.answer.as_mut_ptr().cast(),
                24,
                null_mut(),
                &mut *guard.overlapped,
            );
            if ok != 0 || GetLastError() != PENDING {
                return None;
            }
            guard.done = false;
            Some(guard)
        }
    }

    /// True when somebody is at the door.
    pub fn wait(&mut self, ms: u32) -> bool {
        self.done |= unsafe { WaitForSingleObject(self.event.0, ms) } == 0;
        self.done
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.done {
            // Windows still wants to write to our memory, so call that off first.
            unsafe {
                CancelIoEx(self.file.0, &*self.overlapped);
                GetOverlappedResult(self.file.0, &*self.overlapped, &mut 0, 1);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub pid: u32,
    pub path: String,
    pub parent: Option<String>,
}

impl Program {
    pub fn name(&self) -> &str {
        file_name(&self.path)
    }

    fn open(&self, access: u32) -> Option<Owned> {
        Owned::new(unsafe { OpenProcess(access, 0, self.pid) })
    }

    pub fn freeze(&self) -> Option<Frozen> {
        const SUSPEND_AND_TERMINATE: u32 = 0x801;
        let process = self.open(SUSPEND_AND_TERMINATE)?;
        (unsafe { NtSuspendProcess(process.0) } >= 0).then_some(Frozen(process))
    }
}

pub struct Frozen(Owned);

// A process handle can be used from any thread.
unsafe impl Send for Frozen {}

impl Frozen {
    pub fn kill(self) -> bool {
        unsafe { TerminateProcess(self.0 .0, 1) != 0 }
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        unsafe { NtResumeProcess(self.0 .0) };
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn program_path(pid: u32) -> Option<String> {
    const QUERY_LIMITED: u32 = 0x1000;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        let process = Owned::new(OpenProcess(QUERY_LIMITED, 0, pid))?;
        let ok = QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len);
        (ok != 0).then(|| String::from_utf16_lossy(&path[..len as usize]))
    }
}

/// The number Windows uses internally for one of its functions.
fn call_number(name: &str) -> Option<u16> {
    unsafe {
        let code = GetProcAddress(GetModuleHandleW(wide("ntdll.dll").as_ptr()), name.as_ptr());
        // mov r10, rcx; mov eax, number
        let expected = [0x4C, 0x8B, 0xD1, 0xB8];
        if code.is_null() || std::slice::from_raw_parts(code, 4) != expected {
            return None;
        }
        Some(code.add(4).cast::<u16>().read_unaligned())
    }
}

/// Who is trying to open a guarded file right now? Opening a file normally
/// takes no time at all, so the one that's stuck doing it is the one we want.
pub fn who_is_waiting() -> Option<Program> {
    for _ in 0..4 {
        if let Some(program) = stuck_program() {
            return Some(program);
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    None
}

fn stuck_program() -> Option<Program> {
    const PROCESSES: u32 = 5;
    const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
    const PROCESS_SIZE: usize = 256;
    const THREAD_SIZE: usize = 80;
    let calls = [call_number("NtCreateFile\0")?, call_number("NtOpenFile\0")?];

    // u64 because the structures in it have to be aligned
    let mut buffer = vec![0u64; 1 << 18];
    loop {
        let size = (buffer.len() * 8) as u32;
        let out = buffer.as_mut_ptr().cast();
        match unsafe { NtQuerySystemInformation(PROCESSES, out, size, null_mut()) } {
            0 => break,
            TOO_SMALL => buffer = vec![0u64; buffer.len() * 2],
            _ => return None,
        }
    }

    let bytes = |at: usize| unsafe { buffer.as_ptr().cast::<u8>().add(at) };
    let small = |at: usize| unsafe { bytes(at).cast::<u32>().read() };
    let mut parents = HashMap::new();
    let mut newest: Option<(u32, u32)> = None;
    let mut process = 0;
    loop {
        let pid = small(process + 80);
        parents.insert(pid, small(process + 88));
        for i in 0..small(process + 4) as usize {
            let thread = process + PROCESS_SIZE + i * THREAD_SIZE;
            let (since, tid, state) = (small(thread + 24), small(thread + 48), small(thread + 68));
            const WAITING: u32 = 5;
            let newer = newest.map_or(true, |(best, _)| since > best);
            if state == WAITING
                && newer
                && pid != std::process::id()
                && last_call(tid).is_some_and(|call| calls.contains(&call))
            {
                newest = Some((since, pid));
            }
        }
        match small(process) {
            0 => break,
            next => process += next as usize,
        }
    }
    let (_, pid) = newest?;
    Some(Program {
        pid,
        path: program_path(pid)?,
        parent: parents
            .get(&pid)
            .and_then(|parent| program_path(*parent))
            .map(|path| file_name(&path).to_string()),
    })
}

/// What a waiting thread asked Windows for.
fn last_call(tid: u32) -> Option<u16> {
    const QUERY_AND_CONTEXT: u32 = 0x48;
    const LAST_CALL: u32 = 21;
    let mut info = [0u64; 3];
    unsafe {
        let thread = Owned::new(OpenThread(QUERY_AND_CONTEXT, 0, tid))?;
        let out = info.as_mut_ptr().cast();
        let result = NtQueryInformationThread(thread.0, LAST_CALL, out, 24, null_mut());
        (result >= 0).then_some(info[1] as u16)
    }
}

fn message(text: &str, kind: u32) -> i32 {
    const WARNING: u32 = 0x30;
    const ON_TOP: u32 = 0x5_0000;
    let (text, title) = (wide(text), wide("mousetrap"));
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            kind | WARNING | ON_TOP,
        )
    }
}

pub fn tell(text: &str) {
    message(text, 0);
}

pub fn ask(text: &str) -> bool {
    const YES_NO: u32 = 4;
    const YES: i32 = 6;
    message(text, YES_NO) == YES
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn bait(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mousetrap-{name}-{}", std::process::id()));
        std::fs::write(&path, "cheese").unwrap();
        path
    }

    fn thief(path: &Path) -> std::process::Child {
        Command::new("cmd")
            .args(["/c", "type"])
            .arg(path)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn catches_a_program_and_lets_it_go() {
        let path = bait("catch");
        let mut guard = Guard::new(&path).unwrap();
        assert!(!guard.wait(50));
        // looking at the folder is fine
        std::fs::metadata(&path).unwrap();
        assert!(!guard.wait(50));

        let mut child = thief(&path);
        assert!(guard.wait(5000));
        let program = who_is_waiting().unwrap();
        assert_eq!(program.pid, child.id());
        assert_eq!(program.name().to_lowercase(), "cmd.exe");
        assert!(program.parent.unwrap().starts_with("mousetrap"));
        assert!(child.try_wait().unwrap().is_none());

        drop(guard);
        assert_eq!(child.wait_with_output().unwrap().stdout, b"cheese");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_killed_program_got_nothing() {
        let path = bait("kill");
        let mut guard = Guard::new(&path).unwrap();
        let mut child = thief(&path);
        assert!(guard.wait(5000));
        let frozen = who_is_waiting().unwrap().freeze().unwrap();
        drop(guard);
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none());
        assert!(frozen.kill());
        assert_eq!(child.wait_with_output().unwrap().stdout, b"");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_frozen_program_can_go_on() {
        let path = bait("thaw");
        let mut guard = Guard::new(&path).unwrap();
        let child = thief(&path);
        assert!(guard.wait(5000));
        let frozen = who_is_waiting().unwrap().freeze().unwrap();
        drop(guard);
        drop(frozen);
        assert_eq!(child.wait_with_output().unwrap().stdout, b"cheese");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn folders_exist() {
        assert!(documents().unwrap().is_absolute());
        assert!(appdata().unwrap().is_dir());
    }
}
