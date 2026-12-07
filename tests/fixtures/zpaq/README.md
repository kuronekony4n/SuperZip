# ZPAQ fixtures

Archives for `tests/zpaq_read.rs`, made with the reference **zpaq 7.15**
(Matt Mahoney, public domain) from the files in `src/`. Rebuild them with
`make_fixtures.sh` (see the comment at its top); the zpaq download and
executable stay outside the repository.

| File | Made with | Covers |
| --- | --- | --- |
| `m0.zpaq` ... `m5.zpaq` | `zpaq a mN.zpaq data -mN` | every compression level: stored, LZ77, BWT and context mixing models, a subfolder, an empty file |
| `versions.zpaq` | `zpaq a versions.zpaq ver -m2`, twice | two versions: `ver/b.txt` changed, `ver/c.txt` deleted, `ver/d.txt` a copy of `ver/a.txt` (deduplicated) |
| `encrypted.zpaq` | `zpaq a encrypted.zpaq data -m1 -key secret` | encrypted archives are reported as unsupported |
| `streaming.zpaq` (optional) | `zpaq a streaming.zpaq data -method s1.0` | streaming format, stored |
| `streaming_cm.zpaq` (optional) | `zpaq a streaming_cm.zpaq data -method s1.0c0.0.255` | streaming format, modeled |

Dates are set before archiving so the tests can check them: everything in
`data/` is dated 2021-03-04 05:06:07 UTC; in `versions.zpaq`, version 1 is
dated 2021-01-01 10:00:00 UTC and the changed `b.txt` and new `d.txt` are
dated 2022-02-02 12:00:00 UTC.

`src/` holds the input files byte for byte (`.gitattributes` turns off line
ending conversion here):

- `data/hello.txt`, `data/sub/notes.md`: text that compresses well
- `data/sub/random.bin`: 1536 pseudo-random bytes
- `data/empty.txt`: an empty file
- `ver_v1/a.txt`, `ver_v1/b.txt`, `ver_v1/c.txt`: version 1
- `ver_v2/b.txt`: the changed `b.txt` of version 2
