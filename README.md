# samoyed-ime

## Install

The TSF text service is registered machine-wide, so installation requires
administrator approval. Build and launch the GUI installer; it requests UAC
elevation when needed:

```powershell
cargo build --release -p ime_tsf -p ime_installer
.\target\release\samoyed-ime-installer.exe
```

The installer places the DLL and support files in `%ProgramFiles%\SamoyedIME`.
It does not change the default input method.

## Uninstall

Use **Settings > Apps > Installed apps > Samoyed IME**. Windows requests
administrator approval to remove the machine-wide registration.

```powershell
& "$env:ProgramFiles\SamoyedIME\uninstall_user.ps1"
```

If Windows reports that the IME DLL is in use, switch to another input method,
close applications using Samoyed IME, and run the uninstaller again.

## GUI installer

Build the Windows installer application with:

```powershell
cargo build --release -p ime_tsf -p ime_installer
```

For a distributable folder, place `samoyed-ime-installer.exe` and
`ime_tsf.dll` from `target\release` together, with the contents of the
repository's `scripts` folder in a `scripts` subfolder. Keep both
`samoyed-ime.ico` (window and taskbar icon) and `samoyed-ime.png` (high-resolution
installer artwork) in that folder. The GUI provides install and uninstall
buttons and shows the machine-wide installation state.
