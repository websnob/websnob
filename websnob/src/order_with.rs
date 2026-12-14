/// Generates an `OrderWith` impl for a table's `BoxedQuery`.
///
/// Requires an `OrderWith` trait in the calling crate. Callers must call
/// `.into_boxed()` before `.order_with(...)`.
///
/// # Example
/// ```ignore
/// use crate::schema::items as items_table;
/// websnob::impl_order_with!(items_table, id, "name" => name, "id" => id);
///
/// items.filter(f)
///     .into_boxed()
///     .order_with(&sort, desc)
///     .limit(10)
///     .load::<Item>(&mut conn)?;
/// ```
#[macro_export]
macro_rules! impl_order_with {
    ($table:ident, $default_col:ident, $($string:expr => $col:ident),*) => {
        impl<'a> OrderWith<'a> for $table::BoxedQuery<'a, diesel::pg::Pg> {
            type Output = $table::BoxedQuery<'a, diesel::pg::Pg>;

            fn order_with(self, sort: &str, desc: bool) -> Self::Output {
                use diesel::ExpressionMethods;
                use diesel::QueryDsl;
                match (sort, desc) {
                    $(
                        ($string, true) => self.order($table::$col.desc()),
                        ($string, false) => self.order($table::$col.asc()),
                    )*
                    (_, true) => self.order($table::$default_col.desc()),
                    (_, false) => self.order($table::$default_col.asc()),
                }
            }
        }
    };
}
