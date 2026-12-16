use persistence_sqlite::DbResult;
use rusqlite::Connection;
use std::path::PathBuf;

pub(super) mod sealed {
    use rusqlite::Connection;

    pub struct AccessKey;

    pub trait ReadConn {
        fn raw_conn(&self, _key: AccessKey) -> &Connection;
        fn read_store_pin(&self, _key: AccessKey) -> Option<&persistence_fjall::SourceReadHandle> {
            None
        }
    }

    pub trait WriteConn: ReadConn {}

    impl<T: ReadConn + ?Sized> ReadConn for &T {
        fn raw_conn(&self, _key: AccessKey) -> &Connection {
            (**self).raw_conn(_key)
        }
        fn read_store_pin(&self, key: AccessKey) -> Option<&persistence_fjall::SourceReadHandle> {
            (**self).read_store_pin(key)
        }
    }

    impl<T: ReadConn + ?Sized> ReadConn for &mut T {
        fn raw_conn(&self, _key: AccessKey) -> &Connection {
            (**self).raw_conn(_key)
        }
        fn read_store_pin(&self, key: AccessKey) -> Option<&persistence_fjall::SourceReadHandle> {
            (**self).read_store_pin(key)
        }
    }

    impl<T: WriteConn + ?Sized> WriteConn for &T {}
    impl<T: WriteConn + ?Sized> WriteConn for &mut T {}
}

/// Sealed capability trait implemented by read-only and read-write source handles.
pub trait SourceAccessMode: mode_sealed::Sealed {}
pub trait SourceWriteMode: SourceAccessMode {}
#[derive(Debug)]
pub struct ReadOnly;
#[derive(Debug)]
pub struct ReadWrite;
mod mode_sealed {
    pub trait Sealed {}
    impl Sealed for super::ReadOnly {}
    impl Sealed for super::ReadWrite {}
}
impl SourceAccessMode for ReadOnly {}
impl SourceAccessMode for ReadWrite {}
impl SourceWriteMode for ReadWrite {}

pub trait SourceReadAccess: sealed::ReadConn {
    type Mode: SourceAccessMode;

    fn read(&self) -> SourceReadView<'_> {
        SourceReadRef {
            conn: read_conn(self),
            pin: self.read_store_pin(sealed::AccessKey),
        }
    }

    fn read_store_override(&self) -> Option<persistence_fjall::SourceReadHandle> {
        self.read_store_pin(sealed::AccessKey).cloned()
    }

    fn case_root(&self) -> DbResult<Option<PathBuf>> {
        crate::control::database::case_root_from_connection(read_conn(self))
    }

    fn is_autocommit(&self) -> bool {
        read_conn(self).is_autocommit()
    }
    fn in_transaction(&self) -> bool {
        !self.is_autocommit()
    }

    fn data_version(&self) -> DbResult<i64> {
        Ok(read_conn(self).query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    fn database_path(&self) -> Option<PathBuf> {
        read_conn(self).path().map(PathBuf::from)
    }

    fn interrupt_handle(&self) -> SourceInterruptHandle {
        SourceInterruptHandle(read_conn(self).get_interrupt_handle())
    }
}

pub struct SourceInterruptHandle(rusqlite::InterruptHandle);
impl SourceInterruptHandle {
    pub fn interrupt(&self) {
        self.0.interrupt();
    }
}

pub(crate) fn read_conn<S: SourceReadAccess + ?Sized>(session: &S) -> &Connection {
    session.raw_conn(sealed::AccessKey)
}
pub(crate) fn write_conn<S: SourceWriteAccess + ?Sized>(session: &S) -> &Connection {
    session.raw_conn(sealed::AccessKey)
}

#[derive(Clone, Copy)]
pub struct SourceReadRef<'a> {
    conn: &'a Connection,
    pin: Option<&'a persistence_fjall::SourceReadHandle>,
}
pub type SourceReadView<'a> = SourceReadRef<'a>;
impl<'a> SourceReadRef<'a> {
    pub(crate) fn into_connection(self) -> &'a Connection {
        self.conn
    }
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn, pin: None }
    }
}
impl sealed::ReadConn for SourceReadRef<'_> {
    fn raw_conn(&self, _: sealed::AccessKey) -> &Connection {
        self.conn
    }
    fn read_store_pin(&self, _: sealed::AccessKey) -> Option<&persistence_fjall::SourceReadHandle> {
        self.pin
    }
}
impl SourceReadAccess for SourceReadRef<'_> {
    type Mode = ReadOnly;
}

pub(crate) struct SourceWriteRef<'a> {
    conn: &'a Connection,
}
impl<'a> SourceWriteRef<'a> {
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }
}
impl sealed::ReadConn for SourceWriteRef<'_> {
    fn raw_conn(&self, _: sealed::AccessKey) -> &Connection {
        self.conn
    }
}
impl sealed::WriteConn for SourceWriteRef<'_> {}
impl SourceReadAccess for SourceWriteRef<'_> {
    type Mode = ReadWrite;
}
impl SourceWriteAccess for SourceWriteRef<'_> {}

/// Sealed capability trait implemented exclusively by writable source handles and transactions.
pub trait SourceWriteAccess: SourceReadAccess<Mode = ReadWrite> + sealed::WriteConn {}

impl<T: SourceReadAccess + ?Sized> SourceReadAccess for &T {
    type Mode = T::Mode;
}
impl<T: SourceReadAccess + ?Sized> SourceReadAccess for &mut T {
    type Mode = T::Mode;
}
impl<T: SourceWriteAccess + ?Sized> SourceWriteAccess for &T {}
impl<T: SourceWriteAccess + ?Sized> SourceWriteAccess for &mut T {}
