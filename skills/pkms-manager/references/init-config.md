# pkms init-config

Create `~/.config/pkms.toml` if it does not already exist.

```bash
pkms init-config
pkms init-config --project ~/Documents/org
pkms --output-format json init-config --project ~/Documents/org
```

The command fails rather than overwriting an existing config.
