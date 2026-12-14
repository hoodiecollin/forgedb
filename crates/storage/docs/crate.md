The columnar storage facade: a re-export of the native columnar backend.

This crate owns no engine code. It re-exports the whole public surface of
[`forgedb-storage-native`](https://docs.rs/forgedb-storage-native), the positional file-I/O
columnar engine, and that crate's page is where every item below is documented.

Generated code writes `use forgedb_storage::{FixedColumn, VariableColumn, Tombstones};` and
calls the backend directly. It links this crate by name, so the backend can change without
touching generated code or the scaffolds that pin it.
