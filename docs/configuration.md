# Configuration

[README](../README.md) · [Full example](../profiles/full.toml)

The panel reads `$XDG_CONFIG_HOME/menyazaebalibari/config.toml`, normally `~/.config/menyazaebalibari/config.toml`. All sections and keys are optional. Omitting a key uses the built-in value. A list replaces the entire default list. Keys are case-sensitive.

Try a left-hand Glacier layout with a larger map on the opposite edge.

```toml
[theme]
preset = "glacier"

[bar]
position = "left"
width = 72
top = ["workspace", "clock"]
middle = ["tray"]

[minimap]
position = "top-right"
width = 250
height = 165
```

[![Glacier, left-hand bar and top-right map](../screenshots/glacier.png)](../screenshots/glacier.png)

Edit in the GUI or a text editor. The watcher checks the file about every 650 ms, including atomic replacements. Check a proposed file with `menyazaebalibari --check-config PATH`. An invalid file produces a diagnostic on stderr. The bar keeps its last valid configuration, or the defaults on first start.

## Theme

| Key in `[theme]` | Default | Values |
| --- | --- | --- |
| `preset` | `"gold"` | `gold`, `glacier`, `iris`, `moss` |
| `accent` | Palette color | Optional string in `"#RRGGBB"` format. Clear the field or remove the key to use the preset. |
| `radius` | `12` | 0–24 logical pixels for the main surfaces |
| `font` | `"JetBrainsMono Nerd Font"` | A single font family name |
| `animations` | `true` | GTK animations. Camera animation belongs to DriftWM. |

The accent tints the GTK and Cairo palettes. Device state and warning colors stay distinct.

## Bar

| Key in `[bar]` | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | Show the rail. The settings launcher stays available either way. |
| `position` | `"right"` | `left` or `right` |
| `width` | `48` | 48–128 logical pixels |
| `margin` | `20` | 0–96 above and below |
| `spacing` | `5` | 0–24 between groups |
| `opacity` | `0.91` | 0.0–1.0 for the background |
| `autohide` | `false` | Reveal the rail from a two-pixel strip at the edge |
| `reserve_space` | `true` | Ask the compositor to keep applications clear of the rail. Auto-hide always releases this space. |
| `show_layout` | `true` | Show the DriftWM keyboard layout switch in the workspace module |
| `show_overview` | `true` | Show overview buttons and the zoom percentage in the workspace module. Keyboard navigation is independent. |
| `top` | `["workspace"]` | Map, overview and layout switch in DriftWM, workspaces in Hyprland |
| `middle` | `["clock", "tray"]` | Clock with calendar and StatusNotifier tray |
| `bottom` | `["system", "wifi", "bluetooth", "speaker", "mic", "battery", "center"]` | System graphs, devices and control center |

Place each module at most once across all three lists. Omit a module from all three to hide it. Set a list to `[]` to clear it. An enabled bar needs at least one module. The battery module hides itself if the machine reports no battery.

## Minimap

The maps use the DriftWM canvas. The small map lives in the panel's `workspace` module. The floating map can run by itself and never reserves screen space or takes keyboard focus. Both can be visible at once.

### Choose a layout

* **Only the minimap** — In **mzb Settings → Profiles**, preview **Minimap only** and save. This [preset](../profiles/minimap.toml) hides the panel, overview hints, control center and volume and brightness indicators. Run `menyazaebalibari --settings` to reopen the editor. Preview **Default** to bring back the full panel.
* **Keep your shortcuts and controls** — Set `enabled = false` under `[bar]` and use the floating settings below. Leave `[overview]` and `[center]` unchanged. The local center still opens with `menyazaebalibari --open-here` when enabled.
* **Only the compact map** — Keep the panel and its `workspace` module. Under `[minimap]`, enable `compact` and disable `floating`. The small map stays in place when zoomed out. To remove the neighboring buttons, disable `show_layout` and `show_overview` under `[bar]`.
* **Map on demand** — Set `visibility = "manual"` and `layer = "overlay"`, then run `menyazaebalibari --toggle-minimap` to show or hide it.

For a translucent map that stays above applications and lets clicks through, edit the existing `[minimap]` section. Set `click_through = false` to select windows from the map instead.

```toml
[minimap]
enabled = true
floating = true
visibility = "always"
layer = "overlay"
show_in_fullscreen = true
click_through = true
opacity = 0.8
position = "top-right"
```

### Settings

| Key in `[minimap]` | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | Enable the maps |
| `compact` | `true` | Map inside the `workspace` module |
| `floating` | `true` | Enable the independent corner map |
| `visibility` | `"overview"` | `overview` when zoomed out, `normal` outside overview, `always` at any zoom, `manual` initially hidden |
| `layer` | `"bottom"` | `bottom` behind windows, `top` above windows, `overlay` above panels |
| `show_in_fullscreen` | `false` | Allow a visible map over fullscreen windows. DriftWM uses the overlay layer for this. |
| `hide_when_empty` | `false` | Hide the floating map when there are no canvas windows or fullscreen client on the map's output |
| `click_through` | `false` | Send pointer events through the floating map. This also disables its hover hints. |
| `opacity` | `1.0` | 0.1–1.0 for the entire floating map, including icons |
| `position` | `"bottom-left"` | `top-left`, `top-right`, `bottom-left`, `bottom-right` |
| `width`, `height` | `200`, `140` | 112–600 × 80–420 logical pixels for the large map |
| `margin` | `20` | 0–120 from the chosen corner. A visible fixed panel on the same edge adds its width. |
| `show_icons` | `true` | Icons inside sufficiently large frames on the floating map |
| `show_viewport` | `true` | Outline of the visible canvas area on both maps |
| `show_tooltips` | `true` | Show window titles on hover on both maps |

With the defaults, the floating map appears below 50.1% zoom and the rail switches to zoom controls. At 55% the floating map disappears and the compact map returns. The gap avoids flicker during small zoom adjustments. This zoom rule works even with `overview.enabled = false`. Fullscreen counts as outside overview. Use `always` with `show_in_fullscreen = true` to cover every zoom level and fullscreen.

Click a window frame to focus it. Away from overview, DriftWM decides whether activation resets the zoom. Set `reset_on_activation = false` under `[zoom]` in your **DriftWM** config to keep your current scale. Selecting another window in overview or fullscreen returns you to a centered view.

The map temporarily moves below mzb Settings and the local control center so their controls remain accessible. The floating map follows the panel's output, falling back to the first available display. The focus overlay and return history are per output.

### Toggle and diagnose

For an optional **Super+M** shortcut, add this line to the existing `[keybindings]` section of your DriftWM configuration and reload DriftWM.

```toml
"mod+m" = 'spawn "$HOME/.local/bin/menyazaebalibari" --toggle-minimap'
```

The toggle changes only the current session. In `always` and `manual` it survives zoom changes. In `overview` and `normal` it lasts until the zoom rule changes. Switching modes or disabling the floating map resets it. The fullscreen and empty-canvas filters still apply. Both `enabled` and `floating` must be on.

If a map is missing, run `menyazaebalibari --check-config` and `menyazaebalibari --diagnose`. The latter compares saved settings with the layers DriftWM reports, using IPC or the state file. A preview, session toggle, zoom rule or fullscreen filter can explain a difference. A visible `bottom` layer can still be behind a window. The report omits window titles and application IDs.

## Overview

All switches in `[overview]` default to `true`.

| Key | Effect |
| --- | --- |
| `enabled` | Show the panel's DriftWM overview layer and controls |
| `arrows` | Draw direction markers for eligible neighbors |
| `letters` | Enable the keyboard picker. Codes expand to more letters on large canvases. |
| `window_titles` | Show window badges and the selected title in the hint strip |
| `frames` | Outline focus and dim other windows. The picker still highlights its selection. |
| `hud` | Show the overview shortcut strip when space allows. The picker keeps its own prompt. |
| `history_limit` | 0–256 steps per output, default 64. Zero disables step history while retaining cancellation. |
| `timeout` | 3–120 seconds of picker inactivity, default 15 |

These switches control the panel. Global keybindings, the native mouse interaction threshold and camera speed are compositor settings. See [keyboard navigation](#keyboard-navigation) for the overview and picker shortcuts. If a key has no Latin letter in the current layout, the picker also checks your other configured keyboard groups. Selection is confirmed on key release. A manual pinch has no stored entry, so cancellation centers the current window.

## Control center

| Key in `[center]` | Default | Effect |
| --- | --- | --- |
| `enabled` | `true` | Enable the center and gear |
| `width`, `height` | `772`, `540` | Requested size, 380–1400 × 250–1200. The local popup is constrained by the screen. |
| `system_left` | `false` | Place the system column first |
| `quick`, `sliders`, `media`, `system` | `true` | Independently show quick toggles, levels, MPRIS and system statistics |
| `osd` | `true` | Transient volume, microphone and brightness indicators |

Leave at least one section enabled when the center is on. The layout stacks vertically below 696 logical pixels. Both presentations share player selection, levels and device sources. The app pauses extra polling when the center is closed or outside the visible canvas.

## DriftWM

Spatial and Full Rice install the [standalone example](../integration/driftwm/config.toml) under `$XDG_CONFIG_HOME/menyazaebalibari/driftwm/config.toml` with paths resolved for the selected profile.

### Display and input defaults

A fresh Spatial or Full Rice installation requests **1920×1080 at 1× scale**. The wildcard matches any connector without an explicit entry. DriftWM selects the display’s preferred mode if Full HD is unavailable. The example leaves the refresh rate and monitor positions to DriftWM. The keyboard uses the US layout and the Super modifier.

```toml
[[outputs]]
name = "*"
mode = "1920x1080"
scale = 1.0
```

For native resolution on every display, change the mode to `"preferred"`. Each named output replaces the wildcard settings for that connector. For details, see [DriftWM outputs](https://github.com/malbiruk/driftwm/blob/v0.21.1/docs/config.md#outputs).

### Existing DriftWM setup

1. If a compositor config already exists, add the bar command to its existing `autostart` list. Keep a single launch method. Running a second copy asks the existing process to open the control center.
2. Merge the bindings under `[keybindings]` beginning at the spatial navigation comment. Check for overlaps. Keep the `MoveFocus` calls so the keyboard uses the same geometric rules as the arrows. The example falls back to native movement if the bar is unavailable.
3. Set `interact_min = 0.501` under `[zoom]`. Keep `fit_padding = 80.0` for the example layout. Adjust `[navigation].camera_speed`, `[zoom].step` and the `[background]` shader or texture in DriftWM.
4. Check with `driftwm --check-config`. In a running session, apply with `driftwm msg action reload-config`. Start the bar once manually if this is the first install in that session.

### Keyboard navigation

With the Spatial or Full Rice bindings, you can navigate between windows entirely from the keyboard. Try **Super+S**, **Super+Right**, then **Super+S** again with a window to your right. Reopen the overview to see the new selection. **Super+Esc** returns to the view you had when you entered.

In the [letter picker](../screenshots/hints.png), release Super after **Super+H**. Type a window's label to jump directly, or preview with the arrow keys, **Tab** or **Shift+Tab**. **Backspace** removes the last letter or revisits the previous preview. **Enter** confirms the preview. **Esc** dismisses the picker without choosing a window.

| mzb shortcut | Action |
| --- | --- |
| Super+S | Fit the canvas or center the chosen window |
| Super+arrows | Move focus, following visible arrow hints |
| Super+Space | Center the selection |
| Super+Backspace / Super+Esc | Step back / cancel this visit |
| Super+H | Show letter labels |
| Super+G | [Search with Fuzzel](../screenshots/search.png) by title, project or app, then press Enter |
| Super+Shift+B / Super+Shift+C | Settings / control center on the canvas |

The [example config](../integration/driftwm/config.toml) also binds these actions directly in DriftWM.

| DriftWM shortcut | Action |
| --- | --- |
| Super+= / Super+- / Super+0 | Zoom in / zoom out / reset zoom |
| Super+C / Super+V | Center the focused window / fit it to the screen |
| Super+Shift+F / Super+T | Toggle fullscreen / toggle pinning to the screen |
| Super+Q | Close the focused window |
| Super+Return / Super+D | Kitty / Fuzzel |
| Super+R / Super+Ctrl+Shift+Q | Reload compositor config / quit DriftWM |

To change a shortcut, edit `[keybindings]` in `~/.config/driftwm/config.toml`, check it with `driftwm --check-config` and reload with `driftwm msg action reload-config`. The mzb settings editor changes the panel's TOML. The on-screen shortcuts refer to the example bindings.

## Profiles and saving

`Ctrl+S` saves a draft through a temporary file in the same directory. The editor updates changed values in place where possible, preserving unrelated TOML and comments. It reads symlinked configurations but refuses to replace the link. If the config changes externally during a preview, export the draft or reload the disk version with **Revert**.

**Profiles** exports a complete TOML to `menyazaebalibari/presets/` under the configuration directory. Existing names are protected. Drop another TOML there and reopen that page to preview it. A preset replaces the full mzb draft. It does not install extra helpers, change keybindings or switch wallpaper.

## Installation and recovery

| Destination | Contents |
| --- | --- |
| `~/.local/bin/menyazaebalibari` | Executable |
| `$XDG_CONFIG_HOME/menyazaebalibari/` | Config, presets and optional `driftwm/` and `assets/` |
| `$XDG_CONFIG_HOME/driftwm/config.toml` | Spatial or Full Rice compositor config, created when missing |
| `$XDG_DATA_HOME/applications/menyazaebalibari-settings.desktop` | Launcher for the editor |
| `$XDG_STATE_HOME/menyazaebalibari/installs/` | Private backup folders and transaction manifests |

XDG defaults are `~/.config`, `~/.local/share` and `~/.local/state`. The installer accepts `--binary PATH` for an existing build. `--dry-run` previews destinations without compiling or writing files.

For a fresh map-only setup run `./install.sh --profile minimap` and launch `~/.local/bin/menyazaebalibari` from DriftWM. Like Minimal, it leaves your compositor settings and autostart alone. You can add the executable to your existing autostart list. On an existing mzb installation, use **Profiles → Minimap only → Preview → Save** to switch the saved layout.

Switching installation profiles is additive. It keeps existing presets, bar and DriftWM configs unless the corresponding replace flag is supplied. Installed helpers and bundled media can be refreshed and are backed up. A smaller profile does not delete assets from a larger one. For an intentional reset, inspect the plan first.

```sh
./install.sh --profile full --replace-config --replace-driftwm --dry-run
```

`--replace-config` replaces the bar settings. `--replace-driftwm` replaces the compositor configuration, including personal startup commands and keybindings. Remove only the flags you do not want before running without `--dry-run`.

```sh
./install.sh --rollback --dry-run
./install.sh --rollback
```

Rollback works one installation at a time, newest first. It compares file hashes, modes and backup data before restoring. A changed file stops the whole rollback. Use `--rollback --keep-edits` to skip subsequent edits. Backups and empty directories remain on disk. Restart the panel after replacing its binary. Review any restored compositor settings before reloading.
