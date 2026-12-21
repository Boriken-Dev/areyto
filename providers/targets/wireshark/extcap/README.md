# areyto-extcap

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)
Wireshark's extcap program for areyto: placed in Wireshark's extcap folder, it lists a person's captures as interfaces,
and when one is started writes it into the fifo Wireshark reads, paced as recorded. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Usage

Wireshark runs it; it reads the node from `AREYTO_URL` (`http://host:port`) and signs in with the key in
`AREYTO_KEY`, both from the environment Wireshark was started with, since Wireshark passes no options when it lists
interfaces. The key is sent as a bearer key and never printed.

```text
areyto-extcap --extcap-interfaces [--extcap-version=X]
areyto-extcap --extcap-interface areyto-<item> --extcap-dlts
areyto-extcap --extcap-interface areyto-<item> --extcap-config
areyto-extcap --extcap-interface areyto-<item> --capture --fifo PATH [--pace original|none] [--extcap-capture-filter F]
```

- Interfaces are `GET /api/v1/items?q=kind:capture`, each item `areyto-<ref>` (the ref the server names it by) shown as `areyto: <title>`.
- A capture is `GET /api/v1/items/<id>/stream`, written into the fifo: as a pcapng with each frame at its recorded
  time (`--pace original`, the default), or as its bytes (`none`). The capture filter is accepted and not applied.
- Exit 0 on success; 1 with the reason on standard error.

## Installation

Copy the program into Wireshark's personal or global extcap folder; Wireshark's About → Folders names both.

## What it follows, and what was measured

- Read: Wireshark's Developer's Guide, "Extcap: Developer Guide"
  (<https://www.wireshark.org/docs/wsdg_html_chunked/ChCaptureExtcap.html>) and the extcap(4) manual
  (<https://www.wireshark.org/docs/man-pages/extcap.html>): the calls Wireshark makes and the `extcap`, `interface`,
  `dlt`, `arg` and `value` lines. Neither says what the fifo must carry; it carries a capture file.
- Measured with Wireshark 4.6.9 (tshark, Linux): with the program in the folder `WIRESHARK_EXTCAP_DIR` names,
  `tshark -D` lists `areyto-<ref> (areyto: <title>)`; `tshark -r <fifo>` reads the paced stream the program writes,
  each frame at its recorded time. Its extcap folders there are `~/.local/lib/wireshark/extcap` (personal) and
  `/usr/libexec/wireshark/extcap` (global). A live capture through `dumpcap`, and Windows and macOS, are not measured.

## Development

```sh
cargo test -p areyto-extcap
```

The tests run it against a fake node.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).
