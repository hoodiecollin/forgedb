# Roadmap

ForgeDB does not keep a list of features planned ahead. Work is chosen from the defects and gaps
found by using the released product.

- **Work in progress:** the [open issues](https://github.com/hoodiecollin/forgedb/issues).
- **Next release:** the open [milestones](https://github.com/hoodiecollin/forgedb/milestones).
  An issue without a milestone is not scheduled.
- **Known limits:** issues labelled `known-gap` are documented gaps that are understood and not
  scheduled yet. [WHAT_V1_IS.md](./WHAT_V1_IS.md) states what ForgeDB guarantees today and what
  it does not.
- **Decided changes:** the browser target (the WASM read replica, `forgedb-storage-web` and the
  `/replicate` endpoint) is removed in 0.6.0. It is a breaking change; see
  [UPGRADING.md](./UPGRADING.md) and [#593](https://github.com/hoodiecollin/forgedb/issues/593).
  Browser support may return later from a new design
  ([#563](https://github.com/hoodiecollin/forgedb/issues/563)).
- **Closed ideas:** issues closed as "not planned" keep their design notes and are reopened if
  a real need appears.
