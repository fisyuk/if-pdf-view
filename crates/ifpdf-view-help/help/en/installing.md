---
related: opening-a-file, settings, report-a-problem
words: install, installation, setup, installer, download, uninstall, remove, upgrade, update, new version, system requirements, macOS, Windows, Linux, Apple silicon, Intel, dmg, exe, flatpak, Flathub, Wayland, Gatekeeper, SmartScreen, Smart App Control, Windows protected your PC, unknown publisher, cannot be opened, cannot check the app, default PDF app, Open With
---
# Installing ifPDF View

Download View at ifpdf.app and install it with the package of your system.

| Your system | Package | What it needs |
|---|---|---|
| macOS | .dmg | macOS 11 or later, on a Mac with Intel or Apple silicon |
| Windows | .exe | 64-bit Windows 10 or 11; no administrator |
| Linux | .flatpak | Wayland and Flatpak, on a 64-bit Intel or AMD computer |

## macOS

1. Open the .dmg file.
2. Drag ifPDF View to the Applications folder.
3. Open it from there.

View has no Apple signature yet, so macOS may stop it the first time.

- If macOS says that it cannot check the app, open **System Settings** > **Privacy & Security**, scroll down and click **Open Anyway**. macOS then asks once more: click **Open Anyway** again. Do not press {key:Enter} there, since the button chosen beforehand is **Move to Trash**. Last, it asks for the name and password of an administrator of this Mac.
- If macOS says that the application "can't be opened", open **Terminal** (**Applications** > **Utilities**), paste the line below and press {key:Enter}. If macOS asks whether Terminal may change apps, allow it. Then open View again.

xattr -dr com.apple.quarantine "/Applications/ifPDF View.app"

To put a newer version over the old one, quit View, drag the new ifPDF View to the Applications folder and let it replace the old one. To remove View, quit it and move ifPDF View from the Applications folder to the Trash.

## Windows

1. Run the .exe file.
2. Keep the folder it offers or pick another, then install. It installs for your account only and needs no administrator.
3. Start View from the Start menu.

View is not signed yet, so Windows may warn you about the setup program.

- If Windows shows "Windows protected your PC", open the details in that window, then click **Run anyway**. Your organization's rules may not allow it.
- If a window "Open File - Security Warning" says that the publisher could not be verified and names an **Unknown Publisher**, click **Run**.
- On Windows 11, **Smart App Control** may block programs that are not signed, View among them. It then does not run on that computer.

To put a newer version over the old one, run the new setup program: it installs into the same folder. If View is open, the setup asks you to close its windows and try again, and **Cancel** leaves the installed version as it was. To remove View, quit it and uninstall **ifPDF View** in Windows **Settings**, among the installed apps.

## Linux

1. Install Flatpak with your distribution's package manager, if you do not have it. After installing Flatpak for the first time, log out and in.
2. Open a terminal in the folder of the downloaded file and run the command below with the name of your file.
3. Start View from your applications menu.

flatpak install --user ./ifPDF-View-VERSION-linux-x86_64.flatpak

If your computer does not have the runtime that View runs on, the installation downloads it from Flathub and needs an internet connection.

To put a newer version over the old one, quit View, run the same install command with the name of the new file and answer **y**. To remove View, quit it and run:

flatpak uninstall --user app.ifpdf.view

## Good to know

- View does not make itself your default PDF application and does not change how other programs are registered. It is in your system's **Open With** list; to make it the default, use your system's own settings.
- On Linux, where neither you nor your desktop chose a default PDF application, PDF files may open in View once it is installed.
- Removing View as described above leaves its settings, logs and disk cache in your account, and any cache folders next to your PDFs. If you install View again, it finds its settings as they were.
- To open files in View, DXF drawings among them, see {page:opening-a-file}.
- With the Flatpak package, a path typed in a terminal needs a permission first: see {page:opening-a-file}.
