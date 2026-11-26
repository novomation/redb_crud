use bincode::{
    config::{self, LittleEndian, NoLimit, Varint},
    Decode, Encode,
};
pub use redb::Database;
use redb::{ReadableDatabase, ReadableTable, TableDefinition};
use std::{marker::PhantomData, ptr::drop_in_place, sync::Arc};
use thiserror::Error;

const BINCODE_DB_CONFIG: config::Configuration<LittleEndian, Varint, NoLimit> = config::standard();

#[derive(Error, Debug)]
pub enum CrudError {
    #[error("Database {0}")]
    Database(#[from] Box<redb::DatabaseError>),
    #[error("DatabaseTransaction {0}")]
    DatabaseTransaction(#[from] Box<redb::TransactionError>),
    #[error("DatabaseTable {0}")]
    DatabaseTable(#[from] Box<redb::TableError>),
    #[error("DatabaseCommit {0}")]
    DatabaseCommit(#[from] Box<redb::CommitError>),
    #[error("DatabaseCommit {0}")]
    DatabaseStorage(#[from] Box<redb::StorageError>),
    #[error("BincodeDecodeError {0}")]
    BincodeDecode(#[from] Box<bincode::error::DecodeError>),
    #[error("BincodeEncodeError {0}")]
    BincodeEncode(#[from] Box<bincode::error::EncodeError>),
}

/// Generic CRUD functions for a redb database table
/// Useses bincode to serialize data and provides the callic crud operations to
/// work on the data.
#[derive(Clone)]
pub struct Crud<K, T>
where
    K: Encode,
{
    db: Arc<Database>,
    td: TableDefinition<'static, &'static [u8], Vec<u8>>,
    name: &'static str,
    phantom_k: PhantomData<K>,
    phantom_t: PhantomData<T>,
}

impl<K, T> std::fmt::Debug for Crud<K, T>
where
    K: Encode,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crud").field("db", &self.db).finish()
    }
}

impl<K, T> Drop for Crud<K, T>
where
    K: Encode,
{
    fn drop(&mut self) {
        unsafe { drop_in_place(self.name as *const _ as *mut str) };
    }
}

fn serialize_key(key: impl Encode) -> Result<Vec<u8>, bincode::error::EncodeError> {
    bincode::encode_to_vec(key, BINCODE_DB_CONFIG)
}

impl<K, T> Crud<K, T>
where
    K: Encode,
{
    /// Creates a new table for the CRUD operations
    pub fn new(db: Arc<Database>, table_name: &str) -> Result<Self, CrudError> {
        // Create a String of the name and leak the name to get a static reference.
        // We manually dropy the memory in the Drop impl
        let table_name = table_name.to_string();
        // Hack to allow a reference on Self. This also removes the lifetime from the TableDefinition.
        // Safety: dropping memory in drop
        let table_name_ptr = table_name.leak();

        let table_def = TableDefinition::new(table_name_ptr);
        let write = db.begin_write().map_err(Box::new)?;
        {
            let _ = write.open_table(table_def).map_err(Box::new)?;
        }
        write.commit().map_err(Box::new)?;

        Ok(Self {
            db,
            td: table_def,
            name: table_name_ptr,
            phantom_k: PhantomData {},
            phantom_t: PhantomData {},
        })
    }

    /// Reads the whole table and returns all values as a list.
    pub fn get_all(&self) -> Result<Vec<(K, T)>, CrudError>
    where
        K: Decode<()>,
        T: Decode<()>,
    {
        let read = self.db.begin_read().map_err(Box::new)?;
        let table = read.open_table(self.td).map_err(Box::new)?;
        let items = table
            .iter()
            .map_err(Box::new)?
            .map(|el| -> Result<(K, T), CrudError> {
                let (key, val) = el.map_err(Box::new)?;
                let val_raw = val.value();
                let key_raw = key.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                let (key, _) = bincode::decode_from_slice::<K, _>(key_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                Ok((key, val))
            })
            .collect::<Result<Vec<_>, _>>();
        items
    }

    /// Reads the whole table and returns all values as a list.
    pub fn get_all_keys(&self) -> Result<Vec<K>, CrudError>
    where
        K: Decode<()>,
    {
        let read = self.db.begin_read().map_err(Box::new)?;
        let table = read.open_table(self.td).map_err(Box::new)?;

        let keys = table
            .iter()
            .map_err(Box::new)?
            .map(|el| -> Result<K, CrudError> {
                let (key, _) = el.map_err(Box::new)?;
                let key_raw = key.value();
                let (key, _) = bincode::decode_from_slice::<K, _>(key_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                Ok(key)
            })
            .collect::<Result<Vec<_>, _>>();
        keys
    }

    /// Returns all values where the predicates evaluate true
    pub fn get_where<F>(&self, predicate: F) -> Result<Vec<(K, T)>, CrudError>
    where
        K: Decode<()>,
        T: Decode<()>,
        F: Fn(&K, &T) -> bool,
    {
        let read = self.db.begin_read().map_err(Box::new)?;
        let table = read.open_table(self.td).map_err(Box::new)?;
        let items = table
            .iter()
            .map_err(Box::new)?
            .map(|el| -> Result<(K, T), CrudError> {
                let (key, val) = el.map_err(Box::new)?;
                let val_raw = val.value();
                let key_raw = key.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                let (key, _) = bincode::decode_from_slice::<K, _>(key_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                Ok((key, val))
            })
            .filter(|el| {
                if let Ok(el) = el {
                    let (key, val) = el;
                    predicate(key, val)
                } else {
                    false
                }
            })
            .collect::<Result<Vec<(K, T)>, _>>();
        items
    }

    /// Get a entry for the given `key`
    pub fn get(&self, key: K) -> Option<T>
    where
        K: Encode,
        T: Decode<()>,
    {
        let read = self.db.begin_read().ok()?;
        let table = read.open_table(self.td).ok()?;
        let scope_raw = table.get(serialize_key(key).ok()?.as_slice()).ok()??;
        let (scope, _) =
            bincode::decode_from_slice::<T, _>(&scope_raw.value(), BINCODE_DB_CONFIG).ok()?;
        Some(scope)
    }

    /// Insert a new entry
    pub fn insert(&self, key: K, val: T) -> Result<(), CrudError>
    where
        K: Encode,
        T: Encode,
    {
        let write = self.db.begin_write().map_err(Box::new)?;
        {
            let mut table = write.open_table(self.td).map_err(Box::new)?;

            table
                .insert(
                    serialize_key(key).map_err(Box::new)?.as_slice(),
                    bincode::encode_to_vec(val, BINCODE_DB_CONFIG).map_err(Box::new)?,
                )
                .map_err(Box::new)?;
        }
        write.commit().map_err(Box::new)?;
        Ok(())
    }

    /// Update an exisiting value via the provided `on_update` callback
    pub fn update<F>(&self, key: K, on_update: F) -> Result<Option<T>, CrudError>
    where
        K: Encode,
        T: Encode + Decode<()>,
        F: Fn(T) -> T,
    {
        let write = self.db.begin_write().map_err(Box::new)?;
        let key_ser = serialize_key(key).map_err(Box::new)?;
        let old_value = {
            let mut table = write.open_table(self.td).map_err(Box::new)?;
            let updated_value = {
                let Some(scope_raw) = table.get(key_ser.as_slice()).map_err(Box::new)? else {
                    return Ok(None);
                };
                let (current_value, _) =
                    bincode::decode_from_slice::<T, _>(&scope_raw.value(), BINCODE_DB_CONFIG)
                        .map_err(Box::new)?;
                on_update(current_value)
            };
            let old: Option<Result<T, CrudError>> = table
                .insert(
                    key_ser.as_slice(),
                    bincode::encode_to_vec(updated_value, BINCODE_DB_CONFIG).map_err(Box::new)?,
                )
                .map_err(Box::new)?
                .map(|old| {
                    let (val, _) =
                        bincode::decode_from_slice::<T, _>(&old.value(), BINCODE_DB_CONFIG)
                            .map_err(Box::new)?;
                    Ok(val)
                });
            old
        };
        write.commit().map_err(Box::new)?;
        match old_value {
            Some(old_value) => Ok(Some(old_value?)),
            None => Ok(None),
        }
    }

    /// Tests if the given `key` exists and returns true on existance.
    pub fn contains_key(&self, key: K) -> Result<bool, CrudError>
    where
        K: Encode,
    {
        let read = self.db.begin_read().map_err(Box::new)?;
        let table = read.open_table(self.td).map_err(Box::new)?;
        let exists = table
            .get(serialize_key(key).map_err(Box::new)?.as_slice())
            .map_err(Box::new)?
            .is_some();
        Ok(exists)
    }

    /// Removes the value. Retruns the old value if the key was present
    pub fn remove(&self, key: K) -> Result<Option<T>, CrudError>
    where
        K: Decode<()>,
        T: Decode<()>,
    {
        let write = self.db.begin_write().map_err(Box::new)?;
        let value = {
            let mut table = write.open_table(self.td).map_err(Box::new)?;
            let value = table
                .remove(serialize_key(key).map_err(Box::new)?.as_slice())
                .map_err(Box::new)?;
            value.map(|val| -> Result<T, CrudError> {
                let val_raw = val.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)
                    .map_err(Box::new)?;
                Ok(val)
            })
        };
        write.commit().map_err(Box::new)?;
        Ok(match value {
            Some(value) => Some(value?),
            None => None,
        })
    }
    /// Removes all values where the predicates evaluate true
    pub fn remove_where<F>(&self, predicate: F) -> Result<(), CrudError>
    where
        K: Decode<()>,
        T: Decode<()>,
        F: Fn(&K, &T) -> bool,
    {
        let write = self.db.begin_write().map_err(Box::new)?;
        {
            let mut table = write.open_table(self.td).map_err(Box::new)?;
            table
                .retain(|key, value| {
                    let key = bincode::decode_from_slice::<K, _>(key, BINCODE_DB_CONFIG);
                    let val = bincode::decode_from_slice::<T, _>(&value, BINCODE_DB_CONFIG);
                    if let (Ok((key, _)), Ok((val, _))) = (key, val) {
                        let remove = predicate(&key, &val);
                        !remove
                    } else {
                        true
                    }
                })
                .map_err(Box::new)?;
        }
        write.commit().map_err(Box::new)?;
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::vec;

    struct MockDb {
        path: String,
        db: Arc<Database>,
    }
    impl MockDb {
        fn new() -> Self {
            let path = Self::random_path();
            Self {
                path: path.clone(),
                db: Arc::new(Database::create(path.as_str()).unwrap()),
            }
        }
        fn random_path() -> String {
            format!("tests_db_{}", uuid::Uuid::new_v4())
        }
    }
    impl Drop for MockDb {
        fn drop(&mut self) {
            std::fs::remove_file(&self.path).unwrap()
        }
    }

    #[test]
    fn smoke() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();

        crud.insert(1, 4567).unwrap();
        let res = crud.get(1);
        assert_eq!(res, Some(4567));
        assert!(matches!(crud.remove(1), Ok(Some(4567))));
        assert!(crud.get(1).is_none());
    }

    #[test]
    fn test_drop() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();

        crud.insert(1, 4567).unwrap();
        drop(crud);
    }
    #[test]
    fn test_has_no_key() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
        assert!(!crud.contains_key(0).unwrap());
    }

    #[test]
    fn test_get_all() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
        crud.insert(1, 88).unwrap();
        crud.insert(2, 99).unwrap();
        crud.insert(3, 77).unwrap();
        crud.get_all().unwrap();
    }

    #[test]
    fn test_get_where() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
        crud.insert(1, 88).unwrap();
        crud.insert(2, 99).unwrap();
        crud.insert(3, 77).unwrap();
        let res = crud.get_where(|_, el| *el > 80);
        assert!(res.is_ok());
        let mut res = res.unwrap();
        assert_eq!(res.len(), 2);
        assert!(matches!(res.pop(), Some((2, 99))));
        assert!(matches!(res.pop(), Some((1, 88))));
    }

    #[test]
    fn test_remove_where() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
        crud.insert(1, 88).unwrap();
        crud.insert(2, 99).unwrap();
        crud.insert(3, 77).unwrap();
        let res = crud.remove_where(|_, val| *val > 80);
        assert!(res.is_ok());
        let left = crud.get_all().unwrap();
        assert_eq!(left, vec![(3, 77)]);
    }

    #[test]
    fn test_update() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone(), "TEST").unwrap();
        crud.insert(0, 55).unwrap();
        let res = crud.update(0, |_| 99).unwrap();
        assert_eq!(res, Some(55));
        assert_eq!(crud.get(0), Some(99));
    }

    #[test]
    fn test_reopen() {
        let path = format!("db_reopen_{}", uuid::Uuid::new_v4());
        {
            let db = Arc::new(Database::create(&path).unwrap());
            let crud = Crud::<i32, i32>::new(db, "TEST").unwrap();
            crud.insert(0, 3).unwrap();
        }
        {
            let db = Arc::new(Database::create(&path).unwrap());
            let crud = Crud::<i32, i32>::new(db, "TEST").unwrap();
            let items = crud.get_all().unwrap();
            assert_eq!(items, [(0, 3)])
        }

        let _ = std::fs::remove_file(path);
    }
}
