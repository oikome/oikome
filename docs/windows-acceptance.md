# Windows App: Real-Computer Acceptance

The Windows app (#48) is built and smoke-tested on every pull request by `.github/workflows/windows.yml` on GitHub's `windows-latest`: it compiles the workspace and the app, runs every Rust test, makes the NSIS installer, and `e2e/windows-smoke.mjs` installs it silently, checks the version, a refused second data center, reattaching after a killed app, quitting with no process left, DuckDB's extensions (Lance included), and a silent uninstall.

What follows needs a person at a Windows computer. Until every step passes, the installer stays a workflow artifact and releases carry no Windows update (architecture, Desktop). Record the Windows edition and build, the installer's workflow run, the date and who tested next to the results.

## Before

- A Windows 11 x64 computer and, once, a Windows 10 22H2 x64 one, each with a standard (not administrator) account.
- The installer from the newest `windows` workflow run of the pull request (the `oikome-windows-x64-installer` artifact).
- A phone with the Oikome app, and a second computer with Oikome, for the network steps.

## Install and first run

1. Open the installer from Downloads. SmartScreen says *Windows protected your PC*: More info, Run anyway. The installer asks for no administrator password and finishes in the account's own folder (`%LOCALAPPDATA%\Oikome`).
2. Oikome opens on the first-run screens. It offers to install the `oikome` command: Install. A new terminal (Windows Terminal, PowerShell, cmd) finds `oikome --version`, and the version matches Settings.
3. Windows Firewall asks whether the data center may use networks: Allow on private networks. Note what it asked.
4. The data is in `C:\Users\<name>\Oikome`. In its `.oikome` folder, Properties › Security lists the account and SYSTEM only.
5. Another standard account on the same computer cannot open `C:\Users\<name>\Oikome\.oikome` (Access denied).

## Notification area

6. Closing the window leaves the Oikome icon in the notification area (it may first be in the overflow ^). The icon is clear on both the light and the dark taskbar.
7. Clicking the icon opens the window; right-clicking shows the status line (Running), Open Oikome and Quit Oikome.
8. While a folder source syncs, the status line says Syncing and the collection's name.
9. Settings › Desktop App says the choices apply to this computer. Turning off background running makes closing the window quit Oikome.
10. Quit Oikome: Task Manager shows no `oikome-desktop.exe` and no `oikome.exe`.

## Launch at login

11. Launch at login is on after the first run (Settings, and Task Manager › Startup apps lists Oikome). Sign out and in: Oikome starts in the notification area without a window, and MCP answers at `http://127.0.0.1:7340/mcp`.
12. Turn it off in Settings, sign out and in: Oikome does not start.

## Data center and command line

13. With the app running, `oikome serve --web` in a terminal refuses, naming the running data center and its address.
14. Quit the app, run `oikome serve --web` in a terminal, open the app: it uses that data center; quitting the app leaves it running.
15. End `oikome-desktop.exe` in Task Manager: the data center keeps running (MCP still answers). Open Oikome: it attaches, and Quit Oikome then stops the data center.
16. `oikome sql` reaches a contact's collection on another network through the running data center (the named pipe), as on the Mac.
17. Drives: plug in a memory stick. Adding a storage location lists it as File Explorer names it (`Label (E:)`), with its free space; the system drive is not listed. A folder on another disk can hold a collection.
18. Files: a file open in Word or Excel while its folder syncs does not stop the sync of the others, and is picked up once closed. Two names differing only in case from Notion or a folder source do not overwrite each other. A collection inside a deep folder path (over 260 characters) syncs and opens.
19. Show in File Explorer opens the folder with the file selected; links in the app open in the default browser.

## Network

20. The phone pairs on the same Wi-Fi and reads the collections; away from home (mobile data) it still reads, through the router's mapped port or hole punching.
21. A contact on the second computer opens a collection shared with them.

## Update and uninstall

22. Install the previous build, then let it update to this one (Restart to Update, with the data center running and a sync in progress): the installer replaces `oikome.exe` without an error, Oikome opens on the new version, and the data is unchanged.
23. Uninstall from Settings › Apps while Oikome and its data center run: both stop, the files are removed, `oikome` is no longer on `PATH` in a new terminal, and `C:\Users\<name>\Oikome` is kept.

## After

When every step passes on both editions, turn on Windows releases and updates (architecture, Desktop: *Not yet*), and mark the official plugins' `windows` support `stable` where they were tried.
