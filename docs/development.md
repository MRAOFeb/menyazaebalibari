# Building and testing mzb

[README](../README.md) · [Configuration](configuration.md)

## Dependencies

The panel is a Linux Wayland client. It needs the layer-shell protocol and session D-Bus. The isolated Wayland checks passed on Arch Linux with DriftWM [0.21.1](https://github.com/malbiruk/driftwm/releases/tag/v0.21.1) and [0.23.0](https://github.com/malbiruk/driftwm/releases/tag/v0.23.0). They use a nested session with one output. Mixed-scale hardware still needs testing. The Hyprland path uses `hyprctl` and the Lua dispatcher interface. It has separate workspace support and was not exercised in the DriftWM test session.

| Purpose | Requirements |
| --- | --- |
| Build | Rust and Cargo 1.88+, a C linker, pkg-config, GTK 4.6+ development files, GdkPixbuf and gtk4-layer-shell |
| Installer | Python 3.11+ with the standard library |
| Spatial navigation | DriftWM with window IDs and IPC, Python 3, `busctl` and `gdbus`. Fuzzel for search. |
| Appearance | Adwaita icons. Papirus Dark and JetBrainsMono Nerd Font give the demo appearance. |
| Levels | WirePlumber `wpctl`, PulseAudio-compatible `pactl` and util-linux `setpriv`. `brightnessctl` for backlight. |
| Network and Bluetooth | NetworkManager `nmcli` and BlueZ `bluetoothctl`. Network credentials stay with NetworkManager. |
| Media and notifications | MPRIS-capable players. Do Not Disturb appears with a working `makoctl`. |
| Example shortcuts | Kitty and Fuzzel, or edit the two launcher lines in the DriftWM example |

Typical Arch package names for the build and desktop are

```text
base-devel rust pkgconf gtk4 gdk-pixbuf2 gtk4-layer-shell python
driftwm systemd glib2 fuzzel kitty adwaita-icon-theme papirus-icon-theme ttf-jetbrains-mono-nerd
wireplumber libpulse util-linux brightnessctl networkmanager bluez-utils mako
```

Choose the utilities matching your hardware. The installer does not manage packages, services or the login session.

## Build from a checkout

```sh
cargo build --release --locked --target-dir target/installer
target/installer/release/menyazaebalibari --check-config profiles/full.toml
./install.sh --profile full --binary target/installer/release/menyazaebalibari --dry-run
```

The panel registers the application ID `org.menyazaebalibari.Bar`. A second invocation with no arguments opens the control center when enabled. To try a build without changing the running desktop, use the isolated test below. Cairo is the default renderer. An explicit `GSK_RENDERER` takes precedence.

## Tests

```sh
./scripts/check
./scripts/check --wayland
```

The first command runs rustfmt, Clippy with warnings denied, Rust tests, profile validation and Python tests. Installer tests use temporary home and XDG directories. With Cargo dependencies already cached, set `CARGO_NET_OFFLINE=true` for an offline run.

The second also needs Xvfb, xauth, dbus-daemon, Python GObject bindings for GTK 4, Mesa software rendering and DriftWM with its winit backend. On Arch look for `xorg-server-xvfb`, `xorg-xauth`, `dbus`, `python-gobject` and `mesa`. Install `xdotool` to include the pointer tests.

[The smoke test](../scripts/smoke.py) creates a disposable home, X display, D-Bus and Wayland session. Only selected utilities are available on its subprocess PATH. It uses the Full Rice compositor setup to autostart Minimap only, checks that the panel and tray stay off, then switches to the full panel. Three GTK tests run in separate processes. The session exercises navigation between three real windows, overview cancellation, letter hints, the local control center with and without a panel, live reload and the editor.

The test also checks minimap visibility, toggling, diagnostics, tray registration and a simulated audio subscription across profile changes. With `xdotool`, it resizes the output and selects a window on the repositioned map. A click through the map then reaches a fullscreen application. After input is restored, clicking the same map frame selects another window and exits fullscreen.

For manual review, check the left and right edges, both map sizes, a panned camera, a closed target and a fullscreen entry. In the editor, move a module between groups, export a profile and try changing the TOML externally before saving.

## Code map

| Component | Entry point |
| --- | --- |
| GTK startup and center actions | [main.rs](../src/main.rs) and [cli.rs](../src/cli.rs) |
| Schema and file handling | [config.rs](../src/config.rs) and [config/file.rs](../src/config/file.rs) |
| Editor, modules and palette | [editor.rs](../src/editor.rs), [rail.rs](../src/rail.rs), [theme.rs](../src/theme.rs) |
| Snapshot stream | [stream.rs](../src/widgets/workspaces/stream.rs) |
| Minimap visibility, layers and input | [presentation.rs](../src/widgets/workspaces/presentation.rs) and [floating.rs](../src/widgets/workspaces/floating.rs) |
| Map projections, picking and overlays | [map.rs](../src/widgets/workspaces/map.rs) and [overview.rs](../src/widgets/workspaces/map/overview.rs) |
| Directional movement and history | [neighbors.rs](../src/widgets/workspaces/map/neighbors.rs), [navigation.rs](../src/widgets/workspaces/map/navigation.rs), [history.rs](../src/widgets/workspaces/map/history.rs) |
| Compositor helpers | [overview.py](../integration/driftwm/overview.py) and [window-search.py](../integration/driftwm/window-search.py) |

mzb subscribes once to DriftWM. The compact map, floating map and overview share the snapshots. Starting with Minimap only skips tray registration and device monitoring. Switching to it from the panel releases the tray and stops audio and recording subscriptions. Enabling the panel again reuses its widgets.

Keyboard movement resolves the target against current IPC state using the same geometry as the arrows. Selection uses window IDs so two instances of one program stay distinct. Overview history is in memory. Window titles, application IDs and local project names are used for hints and search. Use `--diagnose` for a summary without those details.

## Demo materials

[The 32-second demo](mzb.mp4) and the 1920×1080 screenshots show the Full Rice profile in an isolated DriftWM session. The demo uses nine staged windows. The keyboard shortcuts, focus changes, minimap, panel and control center are live. Network, Bluetooth, audio and player controls use test data. The system graphs and clock reflect the capture machine.

The [Minimap only screenshot](../screenshots/minimap.png) shows the live editor and floating map with staged GTK windows. The test session kept the Eclipse background from Full Rice. The standalone installer leaves the background unchanged.

The [animated README preview](../screenshots/navigation.webp) is a short excerpt from the same recording. The [Eclipse landscape](../assets/eclipse.png) was created with ImageGen for this project. Its [GLSL shader](../assets/eclipse.glsl) dims the scene during zoom-out. The soundtrack is the original *Perihelion*. The opening and closing titles use the short name **mzb** for **menyazaebalibari**.

The [MIT license](../LICENSE) covers the project code and documentation. DriftWM runs separately under its own license. Application names, fonts, icons and trademarks shown in the demo belong to their respective owners.
