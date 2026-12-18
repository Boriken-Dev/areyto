# `areyto-extcap` — program header

Header-file-style reference: every public item with its signature, contract and gotchas, so the crate can be used
without reading its source. It ships inside the package and is self-contained. Development documentation lives with
the source at <https://github.com/Boriken-Dev/areyto>.

A binary. MSRV: Rust 1.100. Depends on `areyto-target-wireshark`, `areyto-kit` (`fetch`) and `serde_json`. No `unsafe`.

- Calls, as Wireshark makes them (`--name=value` and `--name value` both read):
  - `--extcap-interfaces`: `extcap {version=<crate version>}{help=https://github.com/Boriken-Dev/areyto}`, then
    `interface {value=areyto-<id>}{display=areyto: <title>}` per capture (braces and line breaks in a title become
    spaces; an item without a title shows its id; one without an id is skipped).
  - `--extcap-dlts`: `dlt {number=1}{name=EN10MB}{display=Ethernet}`; the fifo's file header states the real ones.
  - `--extcap-config`: one selector `--pace` (`original`, the default, or `none`).
  - `--capture --fifo PATH`: streams the item into `PATH` with `areyto_target_wireshark::stream`.
  - `--extcap-version` and `--extcap-capture-filter` are taken and not used. Anything else is an error.
- The node: `AREYTO_URL` (required; a trailing slash is dropped) and `AREYTO_KEY` (optional bearer key, never
  printed). Routes: `GET /api/v1/items?q=type%3Acapture` answering `{"items":[{"id","title"}...]}` (at most 16 MiB),
  and `GET /api/v1/items/<id, percent-escaped>/stream` answering the capture's bytes.
- Every interface but `--extcap-interfaces` needs `--extcap-interface areyto-<id>`. Exit 0, or 1 with the reason.
