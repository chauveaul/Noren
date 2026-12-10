//! waybar's `format` strings (fmt-style `{name:spec}` placeholders, `{icon}`, `{:%H:%M}`) and the
//! Pango markup subset noren renders.

pub mod format;
pub mod markup;

pub use format::{
    display_width, format_pow, locale_from_posix, Args, FormatError, FormatString, Locale, Pow,
    Value,
};
