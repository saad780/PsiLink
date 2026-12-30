# Unspire on Linux

Use the Linux download on an x86-64 PC where StarCraft: Remastered already runs through
Battle.net in 64-bit Wine. The same ZIP is intended for Omarchy, Ubuntu and Debian. It
contains the Windows client and a Linux launcher. You can play with Windows users on the
same Unspire version.

## Install

1. Open Battle.net as usual. Make sure StarCraft is up to date. Close StarCraft and leave
   Battle.net open.
2. Download **Unspire for Linux** from [the website](https://unspire.phaise.com) or the
   **Unspire-Linux** ZIP attached to the [release](https://github.com/saad780/unspire/releases).
   Extract the ZIP to a folder in your home directory.
3. Open **Install Unspire** and choose **Install** if prompted. If your file manager asks,
   choose **Run** or **Run as a Program**. If needed, enable **Allow executing file as
   program** under **Properties → Permissions**.

Unspire opens when setup finishes. Next time, search for **Unspire** in the applications
menu. You can close Battle.net and delete the download. Some desktops also offer **Play on
LAN** when you right-click the launcher.

The installer looks for your running Battle.net app, including installations started by
native Lutris with Wine. It reuses that copy of Wine and its prefix (the folder containing
`drive_c`). It saves the paths and selected Wine and graphics settings locally under
`~/.local/share/unspire` or `$XDG_DATA_HOME/unspire`. It never needs root access. If you
move the game to another prefix or change Wine runners, run setup again.

## Updates

Once connected to an Unspire server that offers updates, the Windows client inside Wine
checks the same signed update feed as Windows players. Choose **Update now** to update it
in place, or **Later** to keep playing. You don't need another ZIP for a client update.
LAN-only sessions have no update server. Use the matching download from the website to
update manually or to replace the Linux menu launcher.

## Bottles, Flatpak and Steam

These launchers can isolate Battle.net from the desktop. If setup detects a managed
environment, choose **Save installer**. It opens your home folder with the included
`Unspire-setup-….exe`. If detection is blocked, use the matching
[Windows installer](https://unspire.phaise.com/download/windows) directly.

Run that file in the existing Battle.net environment. Use **Run Executable** in the
Battle.net bottle, **Run EXE inside Wine prefix** on Battle.net in Lutris, or a prefix
manager such as Protontricks for Battle.net's Steam entry. Adding the installer to Steam
as a separate game can create an empty prefix.

Use the same manager to open `%LOCALAPPDATA%\Programs\Unspire\Unspire.exe` for later
launches. Keep the original Battle.net shortcut and runner settings.

## Troubleshooting

- **Setup cannot find Battle.net.** Leave only the Battle.net instance you use for
  StarCraft running. Choose **Try again** or reopen the installer. If your desktop
  lacks Zenity, KDialog and xmessage, setup starts automatically when it finds a
  single suitable session. Errors go to desktop notifications when available.
- **StarCraft is missing.** Select the folder containing `x86` and `x86_64`. For games
  on another drive, check that the drive is visible in Battle.net's Wine environment.
- **Unspire cannot close.** Quit it completely, including its tray icon, and run the
  latest installer. Older versions can report this on a fresh Wine installation.
- **Private server certificate.** Place the verified certificate under
  `%USERPROFILE%\.unspire\` inside the prefix. Launcher logs are in
  `%APPDATA%\Unspire-Local\logs`.

For diagnostics, run `"./Install Unspire" --check` from the extracted folder. It prints
the detected prefix and runner without installing anything. If necessary, specify both
paths explicitly for a native Wine installation.

```sh
"./Install Unspire" --prefix "$HOME/Games/battlenet" --wine /usr/bin/wine
```

## Building the installer

From the repository root, use Go 1.22 or newer and `zip` on Linux. Pass the exact Windows
installer for the release and an output path. The build embeds the installer and creates
a standalone launcher for the desktop menu.

```sh
(cd tools/linux && go test ./... && go vet ./...)
tools/linux/build.sh dist/Unspire-setup-12.10.6.exe dist/Unspire-Linux-12.10.6.zip
```
