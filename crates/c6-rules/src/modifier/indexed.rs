// Reject discriminant gaps at compile time so packed indices grow with each enum.
macro_rules! indexed_enum {
    ($(#[$attr:meta])* pub enum $name:ident { $($item:ident $(= $id:literal)?),+ $(,)? }) => {
        $(#[$attr])*
        pub enum $name { $($item $(= $id)?),+ }

        impl $name {
            pub const COUNT: usize = {
                let ids = [$(Self::$item as usize),+];
                let mut i = 0;
                while i < ids.len() {
                    assert!(ids[i] == i);
                    i += 1;
                }
                ids.len()
            };
        }
    };
}
