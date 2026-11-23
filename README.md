# env-guru

**dotenv-style environment configuration for Rust** — `.env` parsing, variable expansion and typed access with defaults, zero dependencies.

For developers coming from Node's [dotenv](https://github.com/motdotla/dotenv) / [dotenv-expand](https://github.com/motdotla/dotenv-expand) or Go's [godotenv](https://github.com/joho/godotenv) who want the familiar 12-factor workflow without pulling a config framework.

## Usage

```rust
use env_guru::Env;

let env = Env::parse(
    "BASE=/srv\nAPP=$BASE/app\nPORT=8080\nDEBUG=yes\n",
).unwrap();

assert_eq!(env.get("APP"), Some("/srv/app"));
assert_eq!(env.int_or("PORT", 3000), 8080);
assert!(env.boolean("DEBUG").unwrap());
```

Loading from disk returns a plain `Env` map — merge it with `Env::from_env()` and your own defaults to keep configuration explicit and testable:

```rust
use env_guru::Env;

let file = Env::load(".env")?;
let mut config = Env::from_env();
config.merge(file);
let port = config.int_or("PORT", 8080);
```

## Syntax

- `KEY=VALUE`, blank lines and `#` comments; `export KEY=VALUE` accepted.
- Unquoted values: trimmed, trailing ` # comment` cut.
- `'single quotes'`: literal, no expansion.
- `"double quotes"`: `\n \t \r` escapes and `$VAR` / `${VAR}` / `${VAR:-default}` expansion against the parsed file.
- `\$` escapes a literal dollar; unknown variables expand to empty.

## API

- `Env::parse(str)`, `Env::load(path)`, `Env::from_env()`, `Env::from_map(iter)`.
- `get`, `get_or`, `require` — strings with `VarError::Missing`.
- `int`/`float`/`boolean` (+ `*_or` defaults) — typed access with `VarError::Parse` on bad values.
- `parse(input) -> BTreeMap` and `expand_with(value, lookup)` — the pure building blocks.

## License

Licensed under either of MIT or Apache-2.0, at your option.

Name is a tribute to dotenv and its ports; this crate has no code shared with them and is an independent implementation for Rust.
