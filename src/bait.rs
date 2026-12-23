//! The fake files. Nothing in them is real, and nothing real is ever touched.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const PASSWORDS: &str = "\
gmail      mia.keller.88@example.com   Sunflower!2019
facebook   mia.keller.88@example.com   Sunflower!2019
paypal     mia.keller.88@example.com   sunfl0wer_PP
bank       user 4471902                Biscuit2211!
netflix    mia.keller.88@example.com   movienight7
wifi       kellerhome                  biscuitthedog
";

const SEED: &str = "\
wallet recovery words - DO NOT LOSE

lemon anchor velvet crawl biscuit orbit
harvest tiny puzzle meadow shrug copper
";

const WALLET: &str = "\
{\"seed_version\": 18, \"use_encryption\": false, \"wallet_type\": \"standard\", \
\"keystore\": {\"type\": \"bip32\", \"seed\": \"lemon anchor velvet crawl biscuit orbit \
harvest tiny puzzle meadow shrug copper\"}}
";

pub struct Bait {
    pub path: PathBuf,
    /// None for a file that belongs to the user.
    content: Option<&'static str>,
    /// Topmost folder that is only there because of the bait.
    folder: Option<PathBuf>,
}

pub enum Planted {
    Ready,
    /// There is a real file or program in that place.
    Occupied,
}

impl Bait {
    pub fn fake_files(documents: &Path, appdata: &Path) -> Vec<Bait> {
        let loose = |name: &str, content| Bait {
            path: documents.join(name),
            content: Some(content),
            folder: None,
        };
        let wallet = |app: &str, rest: &str| Bait {
            path: appdata.join(app).join(rest),
            content: Some(WALLET),
            folder: Some(appdata.join(app)),
        };
        vec![
            loose("passwords.txt", PASSWORDS),
            loose("wallet recovery words.txt", SEED),
            // places password stealers like to look
            wallet("Exodus", r"exodus.wallet\seed.seco"),
            wallet("Electrum", r"wallets\default_wallet"),
        ]
    }

    pub fn own_file(path: PathBuf) -> Bait {
        Bait {
            path,
            content: None,
            folder: None,
        }
    }

    pub fn is_fake(&self) -> bool {
        self.content.is_some()
    }

    fn is_ours(&self) -> bool {
        self.content
            .is_some_and(|content| fs::read(&self.path).is_ok_and(|b| b == content.as_bytes()))
    }

    /// Writes the fake file, unless something else is already there.
    pub fn plant(&self) -> std::io::Result<Planted> {
        let Some(content) = self.content else {
            fs::metadata(&self.path)?;
            return Ok(Planted::Ready);
        };
        if self.is_ours() {
            return Ok(Planted::Ready);
        }
        if self.folder.as_ref().is_some_and(|folder| folder.exists()) {
            return Ok(Planted::Occupied);
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        // create_new never overwrites, even if the file showed up just now
        match fs::File::create_new(&self.path) {
            Ok(mut file) => file.write_all(content.as_bytes())?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(Planted::Occupied),
            Err(e) => return Err(e),
        }
        Ok(Planted::Ready)
    }

    /// Deletes the fake file if it still is the one we wrote.
    pub fn remove(&self) {
        if !self.is_ours() || fs::remove_file(&self.path).is_err() {
            return;
        }
        let Some(top) = &self.folder else { return };
        for folder in self.path.ancestors().skip(1) {
            // only works on empty folders
            if fs::remove_dir(folder).is_err() || folder == top {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Playground(PathBuf);

    impl Playground {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mousetrap-{name}-{}", std::process::id()));
            fs::create_dir_all(dir.join("docs")).unwrap();
            fs::create_dir_all(dir.join("data")).unwrap();
            Playground(dir)
        }

        fn baits(&self) -> Vec<Bait> {
            Bait::fake_files(&self.0.join("docs"), &self.0.join("data"))
        }

        fn files(&self) -> usize {
            ["docs", "data"]
                .iter()
                .map(|dir| fs::read_dir(self.0.join(dir)).unwrap().count())
                .sum()
        }
    }

    impl Drop for Playground {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn plants_and_cleans_up() {
        let place = Playground::new("clean");
        for bait in place.baits() {
            assert!(matches!(bait.plant(), Ok(Planted::Ready)));
            assert!(matches!(bait.plant(), Ok(Planted::Ready)), "second time");
        }
        assert_eq!(place.files(), 4);
        place.baits().iter().for_each(Bait::remove);
        assert_eq!(place.files(), 0);
    }

    #[test]
    fn real_files_are_left_alone() {
        let place = Playground::new("real");
        let mine = place.0.join(r"docs\passwords.txt");
        fs::write(&mine, "my real ones").unwrap();
        fs::create_dir_all(place.0.join(r"data\Exodus\other")).unwrap();
        let baits = place.baits();
        assert!(matches!(baits[0].plant(), Ok(Planted::Occupied)));
        assert!(matches!(baits[2].plant(), Ok(Planted::Occupied)));
        baits.iter().for_each(Bait::remove);
        assert_eq!(fs::read(&mine).unwrap(), b"my real ones");
        assert!(place.0.join(r"data\Exodus\other").exists());
    }

    #[test]
    fn changed_or_own_files_are_not_deleted() {
        let place = Playground::new("changed");
        let baits = place.baits();
        baits[0].plant().unwrap_or(Planted::Occupied);
        fs::write(&baits[0].path, "somebody typed something here").unwrap();
        baits[0].remove();
        assert!(baits[0].path.exists());
        let own = Bait::own_file(baits[0].path.clone());
        assert!(matches!(own.plant(), Ok(Planted::Ready)));
        own.remove();
        assert!(own.path.exists());
        assert!(Bait::own_file(place.0.join("nothing")).plant().is_err());
    }
}
