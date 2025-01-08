use bincode::{
    Decode, Encode,
    config::{self, LittleEndian, NoLimit, Varint},
};
pub use redb::Database;
use redb::{ReadableTable, TableDefinition};
use std::{borrow::Borrow, marker::PhantomData, ptr::drop_in_place, sync::Arc};
use thiserror::Error;

const BINCODE_DB_CONFIG: config::Configuration<LittleEndian, Varint, NoLimit> = config::standard();

#[derive(Error, Debug)]
pub enum CrudError {
    #[error("Database {0}")]
    Database(#[from] redb::DatabaseError),
    #[error("DatabaseTransaction {0}")]
    DatabaseTransaction(#[from] redb::TransactionError),
    #[error("DatabaseTable {0}")]
    DatabaseTable(#[from] redb::TableError),
    #[error("DatabaseCommit {0}")]
    DatabaseCommit(#[from] redb::CommitError),
    #[error("DatabaseCommit {0}")]
    DatabaseStorage(#[from] redb::StorageError),
    #[error("BincodeDecodeError {0}")]
    BincodeDecode(#[from] bincode::error::DecodeError),
    #[error("BincodeEncodeError {0}")]
    BincodeEncode(#[from] bincode::error::EncodeError),
}

/// Generic CRUD functions for a redb database table
/// Useses bincode to serialize data and provides the callic crud operations to
/// work on the data.
#[derive(Clone)]
pub struct Crud<K, T>
where
    K: redb::Key + 'static,
{
    db: Arc<Database>,
    td: TableDefinition<'static, K, Vec<u8>>,
    name: &'static str,
    phantom_k: PhantomData<K>,
    phantom_t: PhantomData<T>,
}

impl<K, T> std::fmt::Debug for Crud<K, T>
where
    K: redb::Key + 'static,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crud").field("db", &self.db).finish()
    }
}

impl<K, T> Drop for Crud<K, T>
where
    K: redb::Key + 'static,
{
    fn drop(&mut self) {
        unsafe { drop_in_place(self.name as *const _ as *mut str) };
    }
}

impl<K, T> Crud<K, T>
where
    K: redb::Key + 'static,
{
    /// Creates a new table for the CRUD operations
    pub fn new(db: Arc<Database>) -> Result<Self, CrudError> {
        // Create a randum database name and leak the name to get a static reference.
        // We manually dropy the memory in the Drop impl
        let table_name = uuid::Uuid::new_v4().to_string();
        // Hack to allow a reference on Self. Thias also removes the lifetime from the TableDefinition.
        // Safety: dropping memory in drop
        let table_name_ptr = table_name.leak();

        let table_def = TableDefinition::new(table_name_ptr);
        let write = db.begin_write()?;
        {
            let _ = write.open_table(table_def)?;
        }
        write.commit()?;

        Ok(Self {
            db,
            td: table_def,
            name: table_name_ptr,
            phantom_k: PhantomData {},
            phantom_t: PhantomData {},
        })
    }

    /// Reads the whole table and returns all values as a list.
    pub fn get_all(&self) -> Result<Vec<T>, CrudError>
    where
        K: redb::Key,
        T: Decode,
    {
        let read = self.db.begin_read()?;
        let table = read.open_table(self.td)?;
        table
            .iter()?
            .map(|el| -> Result<T, CrudError> {
                let (_, val) = el?;
                let val_raw = val.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)?;
                Ok(val)
            })
            .collect::<Result<Vec<_>, _>>()
    }

    /// Returns all values where the predicates evaluate true
    pub fn get_where<F>(&self, predicate: F) -> Result<Vec<T>, CrudError>
    where
        K: redb::Key,
        T: Decode,
        F: Fn(&T) -> bool,
    {
        let read = self.db.begin_read()?;
        let table = read.open_table(self.td)?;
        table
            .iter()?
            .filter(|el| {
                if let Ok(el) = el {
                    let (_, val) = el;
                    let Ok((val, _)) =
                        bincode::decode_from_slice::<T, _>(&val.value(), BINCODE_DB_CONFIG)
                    else {
                        return false;
                    };

                    predicate(&val)
                } else {
                    false
                }
            })
            .map(|el| -> Result<T, CrudError> {
                let (_, val) = el?;
                let val_raw = val.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)?;
                Ok(val)
            })
            .collect::<Result<Vec<_>, _>>()
    }

    /// Get a entry for the given `key`
    pub fn get<'k>(&self, key: impl Borrow<K::SelfType<'k>>) -> Option<T>
    where
        K: redb::Key,
        T: Decode,
    {
        let read = self.db.begin_read().ok()?;
        let table = read.open_table(self.td).ok()?;
        let scope_raw = table.get(key).ok()??;
        let (scope, _) =
            bincode::decode_from_slice::<T, _>(&scope_raw.value(), BINCODE_DB_CONFIG).ok()?;
        Some(scope)
    }

    /// Insert a new entry
    pub fn insert<'k>(&self, key: impl Borrow<K::SelfType<'k>>, val: T) -> Result<(), CrudError>
    where
        K: redb::Key,
        T: Encode,
    {
        let write = self.db.begin_write()?;
        {
            let mut table = write.open_table(self.td)?;

            table.insert(key, bincode::encode_to_vec(val, BINCODE_DB_CONFIG)?)?;
        }
        write.commit()?;
        Ok(())
    }

    /// Update an exisiting value via the provided `on_update` callback
    pub fn update<'k, F>(
        &self,
        key: impl Borrow<K::SelfType<'k>> + Clone,
        on_update: F,
    ) -> Result<Option<T>, CrudError>
    where
        K: redb::Key,
        T: Encode + Decode + Clone,
        F: Fn(T) -> T,
    {
        let write = self.db.begin_write()?;
        let old_value = {
            let mut table = write.open_table(self.td)?;
            let (old_value, updated_value) = {
                let Some(scope_raw) = table.get(key.clone())? else {
                    return Ok(None);
                };
                let (value, _) =
                    bincode::decode_from_slice::<T, _>(&scope_raw.value(), BINCODE_DB_CONFIG)?;
                (value.clone(), on_update(value))
            };
            table.insert(
                key,
                bincode::encode_to_vec(updated_value, BINCODE_DB_CONFIG)?,
            )?;
            old_value
        };
        write.commit()?;
        Ok(Some(old_value))
    }

    /// Tests if the given `key` exists and returns true on existance.
    pub fn contains_key<'k>(&self, key: impl Borrow<K::SelfType<'k>>) -> Result<bool, CrudError>
    where
        K: redb::Key,
    {
        let read = self.db.begin_read()?;
        let table = read.open_table(self.td)?;
        Ok(table.get(key)?.is_some())
    }

    /// Removes the value. Retruns the old value if the key was present
    pub fn remove<'k>(&self, key: impl Borrow<K::SelfType<'k>>) -> Result<Option<T>, CrudError>
    where
        K: redb::Key,
        T: Decode,
    {
        let write = self.db.begin_write()?;
        let value = {
            let mut table = write.open_table(self.td)?;
            let value = table.remove(key)?;
            value.map(|val| -> Result<T, CrudError> {
                let val_raw = val.value();
                let (val, _) = bincode::decode_from_slice::<T, _>(&val_raw, BINCODE_DB_CONFIG)?;
                Ok(val)
            })
        };
        write.commit()?;
        Ok(match value {
            Some(value) => Some(value?),
            None => None,
        })
    }
    /// Removes all values where the predicates evaluate true
    pub fn remove_where<F>(&self, predicate: F) -> Result<(), CrudError>
    where
        K: redb::Key,
        T: Decode,
        F: for<'k> Fn(K::SelfType<'k>, &T) -> bool,
    {
        let write = self.db.begin_write()?;
        {
            let mut table = write.open_table(self.td)?;
            table.retain(|key, value| {
                let Ok((val, _)) = bincode::decode_from_slice::<T, _>(&value, BINCODE_DB_CONFIG)
                else {
                    return true;
                };
                let remove = predicate(key, &val);
                !remove
            })?;
        }
        write.commit()?;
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

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();

        crud.insert(1, 4567).unwrap();
        let res = crud.get(1);
        assert_eq!(res, Some(4567));
        assert!(matches!(crud.remove(1), Ok(Some(4567))));
        assert!(crud.get(1).is_none());
    }

    #[test]
    fn test_drop() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();

        crud.insert(1, 4567).unwrap();
        drop(crud);
    }
    #[test]
    fn test_has_no_key() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();
        assert!(!crud.contains_key(0).unwrap());
    }

    #[test]
    fn test_get_where() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();
        crud.insert(1, 88).unwrap();
        crud.insert(2, 99).unwrap();
        crud.insert(3, 77).unwrap();
        let res = crud.get_where(|el| *el > 80);
        assert!(res.is_ok());
        let mut res = res.unwrap();
        assert_eq!(res.len(), 2);
        assert!(matches!(res.pop(), Some(99)));
        assert!(matches!(res.pop(), Some(88)));
    }

    #[test]
    fn test_remove_where() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();
        crud.insert(1, 88).unwrap();
        crud.insert(2, 99).unwrap();
        crud.insert(3, 77).unwrap();
        let res = crud.remove_where(|_, val| *val > 80);
        assert!(res.is_ok());
        let left = crud.get_all().unwrap();
        assert_eq!(left, vec![77]);
    }

    #[test]
    fn test_update() {
        let db = MockDb::new();

        let crud = Crud::<u64, u64>::new(db.db.clone()).unwrap();
        crud.insert(0, 55).unwrap();
        let res = crud.update(0, |_| 99).unwrap();
        assert_eq!(res, Some(55));
        assert_eq!(crud.get(0), Some(99));
    }
}
