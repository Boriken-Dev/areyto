# `areyto-replay` — program header

Header-file-style reference: every public item with its signature, contract and gotchas, so the crate can be used
without reading its source. It ships inside the package and is self-contained. Development documentation lives with
the source at <https://github.com/Boriken-Dev/areyto>.

A binary. MSRV: Rust 1.100. Depends on `areyto-target-replay`; on Linux `pnet_datalink` 0.35 (`AF_PACKET`). No
`unsafe` of its own.

```text
areyto-replay --interface NAME [--timing original|top|multiplier=N|pps=N]
```

- Reads frames from standard input as `areyto_target_replay::wire` writes them, waits until each is due
  (`areyto_kit::capture::pace::Pacer`), and sends it on `NAME` only. Exit 0 with `sent N frames` on standard error; 2
  for a usage error (with the usage); 1 for anything else (an unknown interface, a frame that does not read, a send
  that fails).
- Elsewhere than Linux it sends nothing and exits 1 saying so.
- `build.rs` sets the cfg `areyto_netns` when `unshare -rn ip link add …` works on the build machine; the two
  replay tests are ignored with the reason without it. Inside the namespace the test process runs itself again
  (`AREYTO_REPLAY_TEST_INSIDE`).
