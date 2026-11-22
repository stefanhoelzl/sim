# Vendored pprof format

- `profile.proto` and `LICENSE` (Apache-2.0): google/pprof at commit dbd0ed30aa888a30e21ba83b9831ac0e80d41022,
  unmodified (sources/manifest.toml `google-pprof-proto-dbd0ed3`).
- `../src/pprof.rs` is the prost-build 0.14.4 output for this file, checked in unmodified (profiling.md "The pprof file": no
  protoc and no build script). It was generated once in a throwaway crate outside the workspace:
  `protox::compile(["profile.proto"], [<this dir>])` (protox 0.10) and
  `prost_build::Config::new().out_dir(..).compile_fds(..)` (prost-build 0.14). Regenerate the same way when the
  proto or prost changes.
- `../testdata/go-sample.cpu.pb.gz`: a CPU profile written by Go's `runtime/pprof` (google/pprof
  `internal/report/testdata/sample.cpu` at the same commit, Apache-2.0; sources/manifest.toml
  `google-pprof-sample-cpu-dbd0ed3`), the external-writer fixture of the reader tests (profiling.md "Guarantees").
