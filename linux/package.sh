#!/bin/sh
set -eu
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' ../Cargo.toml)
test -n "$version"
dest="$(pwd)/../target/publish-$version"
mkdir -p "$dest"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
src="$work/src"
pkg="$work/pkg"
mkdir -p "$src" "$pkg/DEBIAN" "$pkg/usr/lib/smooth-linux" "$pkg/usr/bin" \
    "$pkg/usr/share/applications" "$pkg/usr/share/icons/hicolor/scalable/apps"
cp launcher.py "$src/__main__.py"
cp monitor/smooth-monitor "$src/monitor.py"
cp monitor/sensors.py task-view/smooth-task-view ../LICENSE "$src/"
printf '%s\n' "$version" > "$src/VERSION"
for cmd in monitor task-view; do
    name="smooth-$cmd"
    cp "$cmd/$name.desktop" "$cmd/$name.svg" "$src/"
    install -m644 "$src/$name.desktop" "$pkg/usr/share/applications/"
    install -m644 "$src/$name.svg" "$pkg/usr/share/icons/hicolor/scalable/apps/"
    printf '#!/bin/sh\nexec /usr/bin/python3 -I /usr/lib/smooth-linux/smooth-linux.pyz %s "$@"\n' "$cmd" > "$pkg/usr/bin/$name"
    chmod 755 "$pkg/usr/bin/$name"
done
python3 -m zipapp "$src" -c -p '/usr/bin/python3 -I' -o "$dest/smooth-linux.pyz"
install -m644 "$dest/smooth-linux.pyz" "$pkg/usr/lib/smooth-linux/"
cat > "$pkg/DEBIAN/control" <<EOF
Package: smooth-task-view
Version: $version
Architecture: all
Maintainer: damian5602 <damian5602@users.noreply.github.com>
Section: utils
Priority: optional
Depends: dbus-bin, python3 (>= 3.9), python3-gi, gir1.2-gtk-3.0, python3-gi-cairo
Description: Smooth Task View and CPU/GPU monitor
 Open the desktop overview and inspect local hardware readings.
EOF
install -Dm644 ../LICENSE "$pkg/usr/share/doc/smooth-task-view/copyright"
dpkg-deb --root-owner-group --build "$pkg" "$dest/smooth-task-view_${version}_all.deb"
