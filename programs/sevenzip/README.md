# 7-Zip for Xinyi

This optional Terminal app uses the ANSI C 7z decoder from Igor Pavlov's public-domain LZMA SDK 26.06. Xinyi supplies the command interface, read-only file access, memory allocator and Terminal output. [Upstream SDK](https://www.7-zip.org/sdk.html)

## Build and install

With Clang and Xinyi's normal Rust nightly toolchain installed, run this from the repository root. Use `--clang PATH` if Clang is outside your PATH.

```sh
python tools/build_7zip.py --output target/7zip/SEVENZIP.XAP
```

Copy the package to the Xinyi drive. Open **Applications**, choose **Install**, enter the package's absolute path (for example, `/SEVENZIP.XAP`), and confirm the review. See the [offline package instructions](../../APP_PACKAGES.md).

In Terminal or the text console, use the path to an archive on your Xinyi drive.

```text
7zip list SAMPLE.7Z
7zip test SAMPLE.7Z
```

`list` and `test` are aliases for `l` and `t`. Listing displays file sizes and directory entries. Testing decompresses entries in memory and checks the stored checksums. Both commands leave the archive unchanged.

The port handles small, unencrypted `.7z` archives using the SDK decoder. It has a 1 MiB input limit, a 4,096-entry limit and an 8 MiB cumulative unpacked limit for testing. Each solid block, the decoded header and decoder state must fit in the app's shared 1 MiB heap. This version supports listing and testing only. Terminal displays non-ASCII filename characters as Unicode escapes.

## Decoder source

`vendor/lzma` contains the unmodified C source subset used by the build and the upstream license notice. The source comes from [lzma2606.7z](https://github.com/ip7z/7zip/releases/download/26.06/lzma2606.7z), SHA-256 `1d9da340870b12712e9068be178a4436fbad785486b62aed6e2aa88ea1e3bb65`.
