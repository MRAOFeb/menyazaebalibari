# mzb roadmap

These are priorities for testing and development. The order can change with [user reports](https://github.com/MRAOFeb/menyazaebalibari/issues).

## Next · Window navigation on real desktops

- **Mixed scale.** Test one 1× output next to a 1.25× or 1.5× output. The arrow, highlight and focused window should agree when moving between outputs.
- **Changing canvases.** Close the target, move a window or unplug a display during selection. Confirm that the next move uses the remaining windows and that cancellation returns to a valid view.
- **Existing configurations.** Make it easier to see which example shortcuts overlap with a user's DriftWM bindings before they merge them.

## Then · Installation and presets

- Test a clean install and rollback on another distribution. Record package names and the versions actually tested.
- Start with one community package based on demand and maintainer interest. Check that upgrades keep the user's TOML and that removal leaves their compositor settings intact.
- Collect small, reusable presets with screenshots, output sizes and the matching TOML. Prioritize a compact laptop layout and a high-contrast layout.

## How to help

Try the [four-step navigation check](CONTRIBUTING.md#test-navigation) and share the display layout and the result. A reproducible case where a highlighted arrow leads to the wrong window takes priority over adding another visual preset.
