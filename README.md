<h1 align="center"><img src="assets/mzb.svg" width="190" alt="mzb"></h1>

<p align="center"><strong>Zoom out. Pick a window. Zoom back in.</strong></p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="https://github.com/MRAOFeb/menyazaebalibari/raw/refs/heads/main/docs/mzb.mp4">Download demo (32 s)</a> ·
  <a href="docs/configuration.md">Configuration</a> ·
  <a href="docs/development.md">Development</a>
</p>

**mzb** (menyazaebalibari) is a Rust and GTK 4 side panel for [DriftWM](https://github.com/malbiruk/driftwm). It adds a live minimap, a keyboard overview and a control center to your Wayland desktop.

<a href="screenshots/overview.png">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="screenshots/overview.png">
    <img width="100%" src="screenshots/navigation.webp" alt="Nine windows on a DriftWM canvas. The selection moves up, right and down, then zooms into the chosen window.">
  </picture>
</a>

Press **Super+S** to see the whole canvas. Hold **Super** and press **↑**, **↓**, **←** or **→** to follow a highlighted arrow. Press **Super+S** again to center the selected window. Reopen the overview and you start on that window.

| To do this | Use the example bindings |
| --- | --- |
| Jump to a window by its [letter label](screenshots/hints.png) | **Super+H**, release Super, then type the label |
| [Search by title, project or app](screenshots/search.png) | **Super+G** with Fuzzel |
| Retrace a step or cancel the whole visit | **Super+Backspace** or **Super+Esc** |
| Open the control center or edit the panel | **Super+Shift+C** or **Super+Shift+B** |

DriftWM manages the canvas, camera, focus and window placement. mzb reads the compositor's IPC stream and uses [one set of rules](src/widgets/workspaces/map/neighbors.rs) to draw the arrows and decide where a keypress lands. The panel also supports a basic Hyprland workspace view. Spatial navigation requires DriftWM.

## Install

Start with a Linux Wayland session that supports layer shell and session D-Bus. You need Rust 1.88+, GTK 4 development files, gtk4-layer-shell and Python 3.11+. Check the [package list and tested versions](docs/development.md#dependencies) for your setup.

```sh
git clone https://github.com/MRAOFeb/menyazaebalibari.git
cd menyazaebalibari
./install.sh --dry-run
./install.sh
```

This installs **Spatial** for your user. Choose a different profile by adding `--profile minimal` or `--profile full` to both installer commands. The dry run lists the changes without compiling or writing files.

| Profile | What you get |
| --- | --- |
| [Minimal](profiles/minimal.toml) | Clock, tray, basic controls and settings. Leaves the compositor alone. |
| [Spatial](profiles/spatial.toml) · default | Minimap, keyboard overview, control center, DriftWM helpers and example keybindings. Keeps your background. |
| [Full Rice](profiles/full.toml) · demo | Spatial plus system meters, the [Eclipse wallpaper](assets/eclipse.png), a zoom-aware shader and a Fuzzel theme. |

**Fresh DriftWM setup** — Spatial and Full Rice create a config with a US keyboard layout and 1920×1080 at 1× scale. DriftWM falls back to the display's preferred mode if needed. Log into DriftWM to start the panel.

**Existing DriftWM setup** — the installer preserves your config. [Merge the example bindings and autostart](docs/configuration.md#existing-driftwm-setup), reload DriftWM and start `~/.local/bin/menyazaebalibari` once. Minimal users can start the same command from their session.

## Customize

Open **mzb Settings** from your launcher or middle-click the gear. Preview Gold, Glacier, Iris or Moss, [reorder modules](screenshots/modules.png), move the [bar and minimap](screenshots/glacier.png) or change the overview. **Ctrl+S** saves. **Esc** discards the preview.

| [Settings](screenshots/settings.png) | [Control center](screenshots/panel.png) |
| --- | --- |
| [![Appearance editor with four palettes](screenshots/settings.png)](screenshots/settings.png) | [![Audio, brightness, media and system controls at the edge of the screen](screenshots/panel.png)](screenshots/panel.png) |

Left-click the gear for a [window on the canvas](screenshots/center.png). Right-click for controls at the edge of the screen at any zoom.

Prefer a text editor? Edit `~/.config/menyazaebalibari/config.toml` or the corresponding path under `$XDG_CONFIG_HOME`. The panel reloads valid changes and keeps the last working settings if an edit fails.

```sh
~/.local/bin/menyazaebalibari --settings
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
