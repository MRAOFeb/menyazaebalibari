<h1 align="center"><img src="assets/mzb.svg" width="190" alt="mzb"></h1>

<p align="center"><strong>Zoom out. Pick a window. Zoom back in. All from your keyboard.</strong></p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#keyboard-navigation">Shortcuts</a> ·
  <a href="https://github.com/MRAOFeb/menyazaebalibari/raw/refs/heads/main/docs/mzb.mp4">Download demo (32 s)</a> ·
  <a href="docs/configuration.md">Configuration</a> ·
  <a href="docs/development.md">Development</a>
</p>

**mzb** (menyazaebalibari) is a Rust and GTK 4 side panel for [DriftWM](https://github.com/malbiruk/driftwm) on Wayland. It adds a live minimap, a window overview and a control center. You can navigate the entire canvas from the keyboard or run [just the minimap](#minimap-without-the-panel).

<a href="screenshots/overview.png">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="screenshots/overview.png">
    <img width="100%" src="screenshots/navigation.webp" alt="Nine windows on a DriftWM canvas. The selection moves up, right and down, then zooms into the chosen window.">
  </picture>
</a>

## Keyboard navigation

With the [example bindings](integration/driftwm/config.toml), press **Super+S** to zoom out. Hold **Super** and use the **arrow keys** to follow the on-screen hints. Press **Super+S** again or **Super+Space** to zoom in on your selection. The next time you open the overview, you start on that window.

| Action | Shortcut |
| --- | --- |
| Jump to a window by its [letter label](screenshots/hints.png) | **Super+H**, release Super, then type the label |
| Preview windows before choosing | **Super+H**, release Super, then use **arrows** or **Tab** / **Shift+Tab** and press **Enter** |
| [Search by title, project or app](screenshots/search.png) | **Super+G**, type a query in Fuzzel and press **Enter** |
| Go back one step in the overview | **Super+Backspace** |
| Cancel and restore the starting view | **Super+Esc** |
| Open the control center | **Super+Shift+C** |
| Open mzb Settings | **Super+Shift+B** |

See the [full shortcut list](docs/configuration.md#keyboard-navigation) for manual zoom, window controls and how to change the bindings.

DriftWM manages the canvas, camera, focus and window placement. mzb reads the compositor's IPC stream and uses [one set of rules](src/widgets/workspaces/map/neighbors.rs) to draw the arrows and decide where a keypress lands. The panel also supports a basic Hyprland workspace view. Spatial navigation requires DriftWM.

## Install

Start with a Linux Wayland session that supports layer shell and session D-Bus. You need GTK 4, gtk4-layer-shell and Python 3.11+. Check the [package list and tested versions](docs/development.md#dependencies) for your setup.

**Arch Linux x86-64** — Download the prebuilt archive and `SHA256SUMS` from the [latest release](https://github.com/MRAOFeb/menyazaebalibari/releases/latest). Run `sha256sum -c SHA256SUMS` in the download directory, then extract the archive. Inside the extracted folder, run the installer with the included binary.

```sh
./install.sh --binary ./menyazaebalibari --dry-run
./install.sh --binary ./menyazaebalibari
```

**Build from source** — Install Rust 1.88+ and the GTK development files, then run the following commands.

```sh
git clone https://github.com/MRAOFeb/menyazaebalibari.git
cd menyazaebalibari
./install.sh --dry-run
./install.sh
```

Both methods install **Spatial** for your user. Choose a different profile by adding `--profile minimap`, `--profile minimal` or `--profile full` to both installer commands. The dry run lists the changes without compiling or writing files.

| Profile | What you get |
| --- | --- |
| [Minimal](profiles/minimal.toml) | Clock, tray, basic controls and settings. Leaves the compositor alone. |
| [Minimap only](profiles/minimap.toml) | A floating DriftWM map above windows, including fullscreen. Leaves the compositor alone. |
| [Spatial](profiles/spatial.toml) · default | Minimap, keyboard overview, control center, DriftWM helpers and example keybindings. Keeps your background. |
| [Full Rice](profiles/full.toml) · demo | Spatial plus system meters, the [Eclipse wallpaper](assets/eclipse.png), a zoom-aware shader and a Fuzzel theme. |

**Fresh DriftWM setup** — Spatial and Full Rice create a config with a US keyboard layout and 1920×1080 at 1× scale. DriftWM falls back to the display's preferred mode if needed. Log into DriftWM to start the panel.

**Existing DriftWM setup** — the installer preserves your config. For Spatial or Full Rice, [merge the example bindings and autostart](docs/configuration.md#existing-driftwm-setup), reload DriftWM and start `~/.local/bin/menyazaebalibari` once. Minimal and Minimap only users can start the same command from their session.

## Minimap without the panel

Open **mzb Settings → Profiles**, click **Preview** next to **Minimap only**, then **Save**. On a fresh install, use `./install.sh --profile minimap` and start `~/.local/bin/menyazaebalibari` in DriftWM. Reopen settings anytime with `~/.local/bin/menyazaebalibari --settings`.

To keep your panel and add an always-on-top map, open **Minimap**, enable **Floating map**, and choose **Always** and **Overlay · above panels**. Turn on **Show over fullscreen windows** for games and video. Click a frame to focus that window, or enable **Pass clicks through to windows**. See [more layouts and an optional shortcut](docs/configuration.md#minimap).

[![Minimap settings with the interactive map in the bottom-left corner and no side panel](screenshots/minimap.png)](screenshots/minimap.png)

## Customize

Press **Super+Shift+B**, launch **mzb Settings** or middle-click the gear. Preview Gold, Glacier, Iris or Moss, [reorder modules](screenshots/modules.png), move the [bar and minimap](screenshots/glacier.png) or change the overview. **Ctrl+S** saves. **Esc** discards the preview.

| [Settings](screenshots/settings.png) | [Control center](screenshots/panel.png) |
| --- | --- |
| [![Appearance editor with four palettes](screenshots/settings.png)](screenshots/settings.png) | [![Audio, brightness, media and system controls at the edge of the screen](screenshots/panel.png)](screenshots/panel.png) |

Press **Super+Shift+C** or left-click the gear to open the [control center on the canvas](screenshots/center.png). **Esc** closes it. Right-click the gear for controls at the edge of the screen at any zoom.

Prefer a text editor? Edit `~/.config/menyazaebalibari/config.toml` or the corresponding path under `$XDG_CONFIG_HOME`. The panel reloads valid changes and keeps the last working settings if an edit fails.

```sh
~/.local/bin/menyazaebalibari --settings
~/.local/bin/menyazaebalibari --toggle-minimap
~/.local/bin/menyazaebalibari --diagnose
~/.local/bin/menyazaebalibari --check-config
~/.local/bin/menyazaebalibari --print-default
```

## Undo an install

```sh
./install.sh --rollback --dry-run
./install.sh --rollback
```

Rollback checks the backup and stops if you edited an installed file. Use `--keep-edits` to preserve those files and undo the other changes. See [installation and recovery](docs/configuration.md#installation-and-recovery).

## Join in

[Report a problem](https://github.com/MRAOFeb/menyazaebalibari/issues/new/choose), [share a test result](CONTRIBUTING.md) or explore the [roadmap](ROADMAP.md). Reports from mixed-scale and multi-monitor setups are especially useful.

[MIT](LICENSE) covers the code and documentation. The [demo](docs/mzb.mp4) uses staged windows, simulated device data, the original track *Perihelion* and an Eclipse landscape made with ImageGen. See [how it was recorded](docs/development.md#demo-materials).
