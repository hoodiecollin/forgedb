The columnar storage facade: a re-export of the native backend crate.

This crate owns no engine code. It re-exports the whole public surface of
[`forgedb-storage-native`](https://docs.rs/forgedb-storage-native), the positional file-I/O
columnar engine, and that crate's page is where every item below is documented.

Generated code writes `use forgedb_storage::{FixedColumn, VariableColumn, Tombstones};` and
calls the backend directly. It never names the backend crate, so the engine can move behind
this facade without a change to generated code or to released scaffolds.
