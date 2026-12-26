# Changes to mega 0.8.0

From https://github.com/Hirevo/mega-rs, under MIT or Apache 2.0.

- `src/http/hashcash.rs`: MEGA answers some requests, mostly sign-ins, with status 402 and a proof of work. It is solved and the request is sent again.
- `src/lib.rs`, `fetch_own_nodes`: an account without shared-folder keys no longer fails.
- `src/utils/mod.rs`, `extract_share_keys`: an unknown kind of key no longer leads to an endless loop, and damaged data no longer to a panic.
- `src/fingerprint.rs`: files uploaded got a wrong date, files under 16 bytes could not be uploaded, and a damaged fingerprint led to a panic.
- `src/lib.rs`: `download_address` and `download_part` read a part of a file.
- `Node` can be cloned.
- Examples and integration tests are left out.