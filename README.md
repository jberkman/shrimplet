# shrimplet

Minimal wiki server. Runs from inetd — reads an HTTP request on stdin, writes the response on stdout. No HTTPS, no CSS, no JavaScript. HTML 2.0 + RFC 1867 (file upload) + RFC 1942 (tables).

Designed for trusted networks (LAN, Tailscale). No auth, no TLS.

## Build

```
cargo build --release
```

## Run

### launchd (macOS)

Create a plist in `~/Library/LaunchAgents/` with `inetdCompatibility` and a socket listener. Point `ProgramArguments` at the binary, set `SHRIMPLET_DIR` and optionally `SHRIMPLET_NAME` in `EnvironmentVariables`, and `StandardErrorPath` for the access log.

```
launchctl load ~/Library/LaunchAgents/com.shrimplet.wiki.plist
```

### inetd (Linux)

```
8080 stream tcp nowait nobody /usr/local/bin/shrimplet shrimplet
```

Set `SHRIMPLET_DIR` via your inetd implementation (xinetd `env =`, or wrap in a shell script).

### ncat (quick test)

```
export SHRIMPLET_DIR=/path/to/wiki
while true; do ncat -l -p 8080 -c /path/to/shrimplet; done
```

## Environment variables

| Variable | Default | Description |
|---|---|---|
| `SHRIMPLET_DIR` | `.` | Wiki directory. Pages are `{name}.md` files here. |
| `SHRIMPLET_NAME` | `shrimplet` | Site name shown on the index page. |

## Storage

Pages are `{name}.md` files in `SHRIMPLET_DIR`. Uploaded files go in `_files/{page}/{filename}`.

Page names are restricted to `[A-Za-z0-9-]` and must not start with `_`. Filenames allow dots for extensions.

## Tests

```
cargo test
```
