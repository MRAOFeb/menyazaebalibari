# Contributing to mzb

A small, repeatable desktop test is a good first contribution. Check [open issues](https://github.com/MRAOFeb/menyazaebalibari/issues) for a matching report, then add your result there or [open an issue](https://github.com/MRAOFeb/menyazaebalibari/issues/new/choose).

## Test navigation

1. Open three windows, including two of the same app. Place one above the others.
2. Press **Super+S**. Note which window each arrow points to. Move with **Super** and an arrow key, then press **Super+S** to confirm.
3. Reopen the overview. Confirm that the last chosen window is highlighted. Move once and press **Super+Esc** to return to the entry view.
4. Try **Super+H**, release Super and type a label. Repeat with the panel on the other side or a second display.

Include your mzb and DriftWM versions, install profile, output sizes, scale factors and the first step that behaved differently. A sketch with windows named A, B and C is enough. Remove home paths, window titles, device addresses, network names and credentials from anything you share. Raw compositor state can contain personal information.

## Change the code

See the [build guide and code map](docs/development.md). For a large change, discuss the approach in an issue first. Keep each pull request focused, describe the behavior before and after, and add a regression test when fixing a bug.

```sh
./scripts/check
./scripts/check --wayland
```

The second command runs the panel in a disposable DriftWM session. Mention which checks you ran and any environment limitations. For visual changes, include an English screenshot of a clean desktop or a short recording with example data.

Keep configuration portable. Resolve user files through XDG directories, keep the example independent of monitor names, and update the [configuration guide](docs/configuration.md) if a setting changes.
