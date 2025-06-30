use std::sync::Arc;

use redb::Database;
use redb_crud::Crud;

fn main() {
    let db = Arc::new(Database::create("mydb.redb").unwrap());

    let crud1 = Crud::<u64, u64>::new(db.clone(), "TEST").unwrap();
    let crud2 = Crud::<u64, u64>::new(db, "TEST2").unwrap();

    crud1.insert(1, 4567).unwrap();
    crud2.insert(1, 4567).unwrap();
}
