ifPDF View

Unpack this folder where you may write, for example into your home folder, and
start the program in it:

    ./ifpdf-view

It updates itself while the folder holds only the files it came with. Keep your
own files elsewhere.

To have it in the applications menu, run this in the folder (its path without
spaces):

    mkdir -p ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
    sed -E "s|^(Try)?Exec=|&$PWD/|" app.ifpdf.view.desktop > ~/.local/share/applications/app.ifpdf.view.desktop
    cp icons/ifpdf-view-256.png ~/.local/share/icons/hicolor/256x256/apps/app.ifpdf.view.png

To remove it, delete the folder and those two files.
