mod bait;
mod win;

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bait::{Bait, Planted};
use win::{Guard, Program};

const HELP: &str = "\
Puts fake password files on your PC and tells you which program opened them.

usage: mousetrap [options] [FILE...]

  --freeze       freeze the program before it can read anything, then ask you
  --allow NAME   don't mind this program, like onedrive.exe (can be repeated)
  --log FILE     write everything to a file too

With FILE it guards your own files instead of fake ones.
Leave it running. Ctrl+C stops it and removes the fake files.";

#[derive(Default)]
struct Options {
    freeze: bool,
    allow: Vec<String>,
    log: Option<File>,
    files: Vec<PathBuf>,
}

/// None when there is nothing left to do, as after --help.
fn options(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--freeze" => options.freeze = true,
            "--allow" => {
                let name = args.next().ok_or("--allow needs a program name")?;
                options.allow.push(name.to_lowercase());
            }
            "--log" => {
                let path = args.next().ok_or("--log needs a file name")?;
                let file = OpenOptions::new().create(true).append(true).open(&path);
                options.log = Some(file.map_err(|e| format!("can't write to {path}: {e}"))?);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("mousetrap {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            _ if arg.starts_with('-') => return Err(format!("don't know {arg}, see --help")),
            _ => options.files.push(arg.into()),
        }
    }
    Ok(Some(options))
}

/// Asks on the screen. When mousetrap is stopped before there is an answer,
/// it's a no, or the program would stay frozen forever.
fn ask(question: String) -> bool {
    let (send, answer) = channel();
    std::thread::spawn(move || send.send(win::ask(&question)));
    loop {
        match answer.recv_timeout(Duration::from_millis(250)) {
            Ok(yes) => return yes,
            Err(RecvTimeoutError::Timeout) if !win::stopped() => {}
            Err(_) => return false,
        }
    }
}

/// `list` has names like onedrive.exe or whole paths, in lower case.
fn allowed(list: &[String], path: &str) -> bool {
    let path = path.to_lowercase();
    list.iter()
        .any(|entry| *entry == path || entry == win::file_name(&path))
}

struct Caught {
    times: u32,
    last: Instant,
}

/// Shared by the threads that watch the files.
struct Watch {
    options: Options,
    color: bool,
    caught: Mutex<BTreeMap<String, Caught>>,
    /// Programs we asked about, and whether that question is still open.
    asked: Mutex<HashMap<(u32, String), bool>>,
}

impl Watch {
    fn line(&self, before: &str, name: &str, after: &str) {
        if self.color && !name.is_empty() {
            println!("{before}\x1b[91m{name}\x1b[0m{after}");
        } else {
            println!("{before}{name}{after}");
        }
        if let Some(mut log) = self.options.log.as_ref() {
            let _ = writeln!(log, "{before}{name}{after}");
        }
    }

    /// Counts the visit. Returns how often this program came and whether it's
    /// worth a new line, because most programs open a file a few times in a row.
    fn count(&self, who: &str) -> (u32, bool) {
        let mut caught = self.caught.lock().unwrap();
        let now = Instant::now();
        let entry = caught.entry(who.to_string()).or_insert(Caught {
            times: 0,
            last: now,
        });
        let quiet = entry.times == 0 || now - entry.last > Duration::from_secs(5);
        entry.times += 1;
        entry.last = now;
        (entry.times, quiet)
    }

    /// Watches one file until the program ends.
    fn guard(&self, bait: &Bait) {
        while !win::stopped() {
            let Some(mut guard) = Guard::new(&bait.path) else {
                if !bait.path.exists() {
                    if bait.is_fake() && matches!(bait.plant(), Ok(Planted::Ready)) {
                        win::dont_index(&bait.path);
                        continue;
                    }
                    self.line("", "", &format!("{} is gone", bait.path.display()));
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            while !guard.wait(250) {
                if win::stopped() {
                    return;
                }
            }
            // The program stays stuck until the guard is dropped.
            match win::who_is_waiting() {
                Some(program) if allowed(&self.options.allow, &program.path) => {}
                Some(program) => self.alarm(bait, program, guard),
                None => {
                    drop(guard);
                    self.stranger(bait);
                }
            }
        }
    }

    fn alarm(&self, bait: &Bait, program: Program, guard: Guard) {
        // Without the Explorer there's no desktop to answer the question on.
        let explorer = r"C:\Windows\explorer.exe";
        let freeze = self.options.freeze && !program.path.eq_ignore_ascii_case(explorer);
        let id = (program.pid, program.path.clone());
        let mut frozen = None;
        if freeze {
            let mut asked = self.asked.lock().unwrap();
            // Either it went for several files at once and is frozen already,
            // or you said it can go on.
            if asked.contains_key(&id) {
                return;
            }
            frozen = program.freeze();
            if frozen.is_some() {
                asked.insert(id.clone(), true);
            }
        }
        drop(guard);

        let (times, new) = self.count(&program.path);
        if new || frozen.is_some() {
            let action = match frozen {
                Some(_) => "tried to open",
                None => "opened",
            };
            let started = program.parent.as_deref().unwrap_or("something that's gone");
            let after = format!(
                " {action} {}\n    {}, pid {}, started by {started}",
                bait.path.display(),
                program.path,
                program.pid
            );
            self.line(&format!("{}  ", win::clock()), program.name(), &after);
        }

        let file = win::file_name(&bait.path.to_string_lossy()).to_string();
        let file = match bait.is_fake() {
            true => format!("the fake file \"{file}\""),
            false => format!("\"{file}\""),
        };
        let about = format!("{}\n{}", program.name(), program.path);
        if let Some(frozen) = frozen {
            let end = ask(format!(
                "{about}\n\ntried to open {file}. It's frozen and hasn't read it.\n\n\
                 End this program? With No it can go on."
            ));
            let result = if !end {
                drop(frozen);
                "can go on"
            } else if frozen.kill() {
                "was ended"
            } else {
                "couldn't be ended"
            };
            // It may still be at the door of another file.
            std::thread::sleep(Duration::from_millis(200));
            self.asked.lock().unwrap().insert(id, false);
            self.line("    ", "", &format!("{} {result}", program.name()));
        } else if times == 1 {
            let text = format!(
                "{about}\n\nopened {file}.\n\nIf that wasn't you, find out what this program is."
            );
            std::thread::spawn(move || win::tell(&text));
        }
    }

    /// Somebody we aren't allowed to look at. No popup, it's mostly the antivirus.
    fn stranger(&self, bait: &Bait) {
        // A frozen program can't be recognised, so it's probably that one.
        if self.asked.lock().unwrap().values().any(|open| *open) {
            return;
        }
        if self.count("something hidden").1 {
            let after = format!(
                " opened {}\n    an antivirus, a Windows service or a program running as admin",
                bait.path.display()
            );
            self.line(&format!("{}  ", win::clock()), "something hidden", &after);
        }
    }
}

fn run() -> Result<(), String> {
    let Some(mut options) = options(std::env::args().skip(1))? else {
        return Ok(());
    };
    let color = win::setup_console();
    let files = std::mem::take(&mut options.files);
    let fake = files.is_empty();
    let wanted: Vec<Bait> = if fake {
        let documents = win::documents().ok_or("can't find your Documents folder")?;
        let appdata = win::appdata().ok_or("can't find your AppData folder")?;
        Bait::fake_files(&documents, &appdata)
    } else {
        files.into_iter().map(Bait::own_file).collect()
    };

    let mut baits = Vec::new();
    for bait in wanted {
        let path = bait.path.display();
        match bait.plant() {
            Ok(Planted::Ready) => {
                println!("  {path}");
                if fake {
                    win::dont_index(&bait.path);
                }
                baits.push(bait);
            }
            Ok(Planted::Occupied) => println!("  {path} skipped, there's something real there"),
            Err(e) => println!("  {path} skipped: {e}"),
        }
    }
    if baits.is_empty() {
        return Err("nothing to watch".into());
    }
    println!("\nWatching. Ctrl+C to stop.\n");

    let watch = Watch {
        options,
        color,
        caught: Mutex::default(),
        asked: Mutex::default(),
    };
    std::thread::scope(|scope| {
        for bait in &baits {
            scope.spawn(|| watch.guard(bait));
        }
    });

    baits.iter().for_each(Bait::remove);
    win::cleaned_up();
    if fake {
        println!("Fake files removed.");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mousetrap: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Result<Option<Options>, String> {
        options(text.split_whitespace().map(String::from))
    }

    #[test]
    fn arguments() {
        let o = args("--freeze --allow OneDrive.exe a.txt b.txt")
            .unwrap()
            .unwrap();
        assert!(o.freeze);
        assert_eq!(o.allow, ["onedrive.exe"]);
        assert_eq!(o.files.len(), 2);
        assert!(args("--allow").is_err());
        assert!(args("--frezee").is_err());
    }

    #[test]
    fn allowing() {
        let list = [
            "onedrive.exe".to_string(),
            r"c:\tools\backup.exe".to_string(),
        ];
        assert!(allowed(&list, r"C:\Program Files\OneDrive\OneDrive.exe"));
        assert!(allowed(&list, r"C:\Tools\Backup.exe"));
        assert!(!allowed(&list, r"C:\Temp\backup.exe"));
        assert!(!allowed(&list, r"C:\Temp\notonedrive.exe"));
    }
}
