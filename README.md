# pillbase-steam

Browse the Steam Workshop for Wallpaper Engine wallpapers without the Windows app.

This small helper sits behind the Workshop tab in [Pillbase](https://github.com/kundule/pillbase)'s settings. It talks to
the Steam client you already have running, so there is no API key and no second login. It can:

- search and sort the Workshop, and filter by type, genre and mature content
- subscribe to a wallpaper and show how the download is going
- unsubscribe, and list what you have

## Install

Pillbase installs it for you on Arch-based systems: **Settings > Wallpaper > Workshop**. By hand:

```sh
git clone https://github.com/kundule/pillbase-steam
cd pillbase-steam
makepkg -si
```

It needs `cargo` to build, and Steam running with an account that owns
[Wallpaper Engine](https://store.steampowered.com/app/431960/). The package is called `ricelin-steam`.

## Good to know

- Steam shows "Playing Wallpaper Engine" while the helper runs.
- If subscribing fails right after your network changed, for example when a VPN went on or off, restart Steam.
- `NOTES.md` is the development log, with the commands the helper takes.

## Credits and licence

- A fork of `skwd-steam` from [skwd-deck](https://github.com/liixini/skwd-deck) by liixini (MIT).
- Includes [steamworks-rs](https://github.com/Noxime/steamworks-rs), Copyright (c) 2018 Matthew Collins (MIT or
  Apache-2.0).
- Building it adds Valve's `libsteam_api.so`, which is proprietary and covered by the Steamworks SDK Access Agreement,
  not by this repo's licence.

MIT licensed: see [LICENSE](LICENSE) and [licenses/](licenses). Not affiliated with Valve or Wallpaper Engine.
