# Testing

Use **cargo nextest** for Rust unit and integration tests. Install it once with `cargo install cargo-nextest --locked`.

- Run the affected scenario group while iterating, for example `cargo nextest run --locked -p c6-ai --test scenarios_movement`.
- Narrow a run by adding a test name or module path, for example `cargo nextest run --locked -p c6-ai --test scenarios_movement orders::crossings`.
- Run all gameplay scenarios with `cargo nextest run --locked -p c6-ai --test 'scenarios_*'`.
- Run the full workspace with `cargo nextest run --locked --workspace`.

Run Rustdoc examples separately with `cargo test --locked --workspace --doc`.
