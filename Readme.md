# redb_crud

[![CI](https://github.com/novomation/redb_crud/actions/workflows/ci.yml/badge.svg)](https://github.com/novomation/redb_crud/actions/workflows/ci.yml)

Simple typed CRUD operations around [redb](https://crates.io/crates/redb) with [bincode](https://crates.io/crates/bincode) (de)serialization.

## Description

`redb_crud` wraps a single table of a [`redb`](https://docs.rs/redb) database and provides
typed, ready to use CRUD operations for it. Keys and values are serialized with `bincode`,
so any type implementing `bincode::Encode` and `bincode::Decode` can be stored.

The database is shared via `Arc<Database>`, hence one database can serve multiple `Crud`
tables — and other tables — at the same time.

## Usage

```rust
use std::sync::Arc;
use redb::Database;
use redb_crud::Crud;

let db = Arc::new(Database::create("mydb.redb").unwrap());
let crud = Crud::<u64, u64>::new(db, "TEST").unwrap();

crud.insert(1, 4567).unwrap();
let res = crud.get(1);
assert_eq!(res, Some(4567));
```

The type parameter of `Crud` defines the types of the key and the value:

```rust
use std::sync::Arc;
use redb::Database;
use redb_crud::Crud;

let db = Arc::new(Database::create("mydb.redb").unwrap());
let users = Crud::<u32, String>::new(db, "USERS").unwrap();

users.insert(1, "Alice".to_owned()).unwrap();
users.insert(2, "Bob".to_owned()).unwrap();

// Predicates are evaluated on the decoded entries
let named_a = users.get_where(|_k, v| v.starts_with('A')).unwrap();
assert_eq!(named_a, vec![(1, "Alice".to_owned())]);

// Update via callback, returns the previous value
let old = users.update(2, |name| name.to_uppercase()).unwrap();
assert_eq!(old, Some("Bob".to_owned()));

// Remove everything matching a predicate
users.remove_where(|k, v| *k == 1).unwrap();
```

## API

| Operation | Description |
|---|---|
| `new` | Creates a new table for the CRUD operations |
| `get` | Reads a single entry by key |
| `get_all` | Reads the whole table and returns all entries as a list |
| `get_all_keys` | Reads the whole table and returns all keys |
| `get_where` | Returns all values where the predicates evaluate true |
| `insert` | Inserts a new entry |
| `update` | Updates an existing value via the provided `on_update` callback |
| `contains_key` | Tests if the given key exists |
| `remove` | Removes a value and returns the old value if the key was present |
| `remove_where` | Removes all values where the predicates evaluate true |

## Notes

- `get` reports any database or deserialization failure as `None`. If "value missing"
  and "operation failed" have to be distinguished, use `contains_key` beforehand.
- Keys and values are stored bincode serialized, so the redb file is not human
  readable.

## License

Licensed under either of MIT or Apache-2.0 at your option.
