# redb CRUD

```rust
let db = Arc::new(Database::create("mydb").unwrap());
let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
crud.insert(1, 4567).unwrap();
let res = crud.get(1);
assert_eq!(res, Some(4567));
```