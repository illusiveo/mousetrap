# mousetrap

Puts a few fake password files on your PC and tells you which program opened them.

Password stealers go through your files looking for things like `passwords.txt` and crypto wallets. Nothing normal has a reason to open a file you never made, so if something does, you want to know.

```
2026-12-23 20:57:24  free_robux.exe tried to open C:\Users\mia\Documents\passwords.txt
    C:\Users\mia\Downloads\free_robux.exe, pid 33388, started by explorer.exe
    free_robux.exe was ended
```

## Download

Get `mousetrap.exe` from the [releases page](https://github.com/illusiveo/mousetrap/releases/latest) and run it. It's a single file for 64-bit Windows 10 and 11 and doesn't need admin. It isn't signed, so SmartScreen will probably complain the first time.

Or build it with Rust:

```
cargo install --git https://github.com/illusiveo/mousetrap
```

## Using it

Start it and leave it running. It writes down who opened a fake file and shows a popup. Open `passwords.txt` in your Documents yourself to see what that looks like. Ctrl+C stops it and removes the fake files again.

```
mousetrap --freeze
```

This is the fun one. The program gets frozen before it can read the file, and you're asked if you want to end it.

```
mousetrap --log caught.txt           keep a file too
mousetrap --allow onedrive.exe       don't mind this program
mousetrap "D:\taxes\2025.pdf"        guard your own file instead of the fake ones
```

## What it puts where

- `passwords.txt` and `wallet recovery words.txt` in your Documents
- fake Exodus and Electrum wallets in AppData, where those programs would keep theirs

Everything in them is made up. If you already have one of these files or programs, it leaves that alone and skips it.

## How it works

Windows has a feature that lets a program finish its work with a file before anybody else gets in. mousetrap asks for that on the fake files, so whoever opens one has to wait at the door for a moment. That's enough time to look for the program that's stuck, and to freeze it.

## Things to know

- It's a trap and not an antivirus. A stealer that only goes for your browser, or doesn't care about these files, walks right past it. Keep Defender on.
- If it catches something real, ending that program isn't the end of it. Scan your PC and change your passwords from another device.
- Some programs can't be looked at without admin, mostly antiviruses and Windows services. Those show up as "something hidden", without a popup and without being frozen.
- Backup and sync programs open everything. If your Documents are in OneDrive, use `--allow onedrive.exe`.
- For your own files, it only works while no other program has them open.

MIT license.
