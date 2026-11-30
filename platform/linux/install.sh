#!/bin/sh
# Installs Model Viewer from this folder.
#
#   ./install.sh                 for you (~/.local), or for everyone
#                                (/usr/local) when run with sudo
#   ./install.sh --prefix DIR    into DIR (DIR/bin, DIR/lib, DIR/share)
#
# Files go to PREFIX/lib/model-viewer (the program), PREFIX/bin/ModelViewer
# (a link to it), and PREFIX/share (menu entry, icon, file types,
# thumbnailer). PREFIX/lib/model-viewer/uninstall.sh removes them again.
# Running it again over an installed copy updates it.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
if [ "$(id -u)" = 0 ]; then
    prefix=/usr/local
else
    prefix="$HOME/.local"
fi
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) prefix="$2"; shift 2 ;;
        --prefix=*) prefix="${1#--prefix=}"; shift ;;
        -h|--help) sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "install.sh: unknown option $1" >&2; exit 2 ;;
    esac
done
prefix="${prefix%/}"

lib="$prefix/lib/model-viewer"
share="$prefix/share"
mkdir -p "$lib" "$prefix/bin" "$share/applications" "$share/mime/packages" \
    "$share/thumbnailers" "$share/icons/hicolor/256x256/apps"

# Copy beside the target and rename over it: a running copy keeps its file.
put() {
    cp "$1" "$2.new"
    chmod "$3" "$2.new"
    mv -f "$2.new" "$2"
}
put "$here/ModelViewer" "$lib/ModelViewer" 755
for f in README.txt THIRD-PARTY-NOTICES.txt LICENSE-MIT.txt LICENSE-APACHE.txt; do
    put "$here/$f" "$lib/$f" 644
done
ln -sf "$lib/ModelViewer" "$prefix/bin/ModelViewer"
put "$here/share/model-viewer.desktop" "$share/applications/model-viewer.desktop" 644
put "$here/share/model-viewer.xml" "$share/mime/packages/model-viewer.xml" 644
put "$here/share/model-viewer.thumbnailer" "$share/thumbnailers/model-viewer.thumbnailer" 644
put "$here/share/model-viewer.png" "$share/icons/hicolor/256x256/apps/model-viewer.png" 644
# The menu entry and thumbnailer run ModelViewer from PATH; point them at
# this copy in case PREFIX/bin is not on it.
sed -i "s|^Exec=ModelViewer|Exec=$lib/ModelViewer|; s|^TryExec=ModelViewer|TryExec=$lib/ModelViewer|" \
    "$share/applications/model-viewer.desktop" "$share/thumbnailers/model-viewer.thumbnailer"

cat > "$lib/uninstall.sh.new" <<UNINSTALL
#!/bin/sh
# Removes Model Viewer from $prefix.
rm -f "$prefix/bin/ModelViewer" \
    "$share/applications/model-viewer.desktop" \
    "$share/mime/packages/model-viewer.xml" \
    "$share/thumbnailers/model-viewer.thumbnailer" \
    "$share/icons/hicolor/256x256/apps/model-viewer.png"
rm -rf "$lib"
command -v update-mime-database >/dev/null && update-mime-database "$share/mime" || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$share/applications" || true
echo "Model Viewer removed from $prefix."
UNINSTALL
chmod 755 "$lib/uninstall.sh.new"
mv -f "$lib/uninstall.sh.new" "$lib/uninstall.sh"

command -v update-mime-database >/dev/null && update-mime-database "$share/mime" || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$share/icons/hicolor" || true

echo "Model Viewer installed in $prefix."
case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "($prefix/bin is not on your PATH; the menu entry works anyway.)" ;;
esac
