# Ricelin Steam Workshop helper: a fork of skwd-steam from skwd-deck (https://github.com/liixini/skwd-deck, MIT,
# by liixini). Built from the local helper/ tree. Links Valve's libsteam_api.so (Steamworks SDK runtime, shipped
# by the steamworks-sys crate), installed next to the binary for personal use.
pkgname=ricelin-steam
pkgver=0.2.0
pkgrel=1
pkgdesc="Steam Workshop helper for the Pillbase shell (browse/subscribe Wallpaper Engine items via the Steam client)"
arch=('x86_64')
license=('MIT' 'LicenseRef-Steamworks')
depends=('gcc-libs' 'glibc')
optdepends=('steam: must be running and logged in to an account that owns Wallpaper Engine')
# rustup also provides cargo, so either satisfies it
makedepends=('cargo')
options=('!lto' '!debug')

build () {
    cd "$startdir/helper"
    export CARGO_TARGET_DIR="$srcdir/target"
    cargo build --release
}

check () {
    cd "$startdir/helper"
    export CARGO_TARGET_DIR="$srcdir/target"
    cargo test --release
}

package () {
    local lib
    lib=$(find "$srcdir/target/release/build" -name libsteam_api.so -print -quit)
    [ -n "$lib" ] || { echo "libsteam_api.so not found in the build output" >&2; return 1; }
    install -Dm755 "$srcdir/target/release/ricelin-steam" "$pkgdir/usr/lib/ricelin-steam/ricelin-steam"
    install -Dm644 "$lib" "$pkgdir/usr/lib/ricelin-steam/libsteam_api.so"
    install -d "$pkgdir/usr/bin"
    ln -s /usr/lib/ricelin-steam/ricelin-steam "$pkgdir/usr/bin/ricelin-steam"
    install -Dm644 -t "$pkgdir/usr/share/licenses/$pkgname" "$startdir"/licenses/*
}
