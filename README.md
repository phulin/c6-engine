# c6-engine

A high-throughput, deterministic Civilization VI (Gathering Storm) simulator built around data-oriented layout and strict compiler-enforced crate boundaries.

## Architecture

```text
c6-core  -->  c6-rules  -->  c6-state  -->  c6-sim  -->  c6-view  -->  c6-ai
```

- **`c6-core`**: Dense typed IDs, fixed-point arithmetic (`MovementPoints`, `Yields`), `BitSet`/`BitMask128`, tombstoned `EntityStore`, precomputed `HexGeometry`, split deterministic `RngStreams`.
- **`c6-rules`**: Immutable `Ruleset`, data-driven capability definitions, and one unified `ModifierEngine` IR compiled into `(TargetKind, Channel)` tables.
- **`c6-state`**: Pure serializable `GameState` (SoA `Board`, flat `DiplomacyMatrix`, zero `#[serde(skip)]`, zero interior mutability) + closed `WorldMut` write barrier emitting typed `Delta`s.
- **`c6-sim`**: Domain mechanics (`movement`, `combat`, `economy`, `progression`, `diplomacy`, `world`, `lifecycle`), prepare/apply `Command` execution, single-timing `EventBus`, and `SimRuntime` derived caches synced from `Delta`s.
- **`c6-view`**: Read-only fog-of-war `PlayerView` and `ActionSpace` enumeration.
- **`c6-ai`**: External major-civ policies, unified `NpcDriver` (Barbarians, City-States, Free Cities), and `MatchRunner`.
