//! Field-less enums whose variants are the file format's own numbers.

/// Defines the enum as written and adds `from_u32`, the inverse of `as u32`.
///
/// One list of variants, so a new one cannot be forgotten in the conversion.
macro_rules! c_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$vmeta:meta])* $variant:ident = $value:literal,)*
        }
    ) => {
        $(#[$meta])*
        pub enum $name {
            $($(#[$vmeta])* $variant = $value,)*
        }

        impl $name {
            /// The variant with this number in the file format, if there is one.
            /// The inverse of `as u32`.
            pub const fn from_u32(value: u32) -> Option<Self> {
                match value {
                    $($value => Some($name::$variant),)*
                    _ => None,
                }
            }
        }
    };
}
pub(crate) use c_enum;
