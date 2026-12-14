/// Generates a function to sync a one-to-many association (child records of a parent).
///
/// Performs a diff-based sync:
/// 1. Load existing child records' identifying column values
/// 2. Delete children no longer present in the new set
/// 3. Insert children that are new (by identifying column)
///
/// # Arguments
/// - `$fn_name` — the name of the generated function
/// - `$table` — the child table (e.g., `incentive_operator_connections`)
/// - `$parent_col` — the FK column pointing to the parent (e.g., `incentive_id`)
/// - `$ident_col` — the column used to identify/diff children (e.g., `operator_id`)
/// - `$insertable` — the Insertable struct type (e.g., `NewIncentiveOperatorConnection`)
///
/// # Example
/// ```ignore
/// websnob::impl_sync_associations!(
///     sync_operator_connections,
///     incentive_operator_connections,
///     incentive_id,
///     operator_id,
///     NewIncentiveOperatorConnection
/// );
///
/// // In a handler:
/// sync_operator_connections(
///     incentive.id,
///     &new_connections,
///     &mut *conn,
/// )?;
/// ```
#[macro_export]
macro_rules! impl_sync_associations {
    ($fn_name:ident, $table:ident, $parent_col:ident, $ident_col:ident, $insertable:ty) => {
        fn $fn_name(
            parent_id: i64,
            children: &[$insertable],
            conn: &mut diesel::PgConnection,
        ) -> diesel::QueryResult<()> {
            use diesel::prelude::*;

            let new_ids: Vec<i64> = children.iter().map(|c| c.$ident_col).collect();

            let existing_ids: Vec<i64> = crate::schema::$table::table
                .filter(crate::schema::$table::$parent_col.eq(parent_id))
                .select(crate::schema::$table::$ident_col)
                .load(conn)?;

            // Delete removed
            let to_remove: Vec<i64> = existing_ids
                .iter()
                .filter(|id| !new_ids.contains(id))
                .copied()
                .collect();
            if !to_remove.is_empty() {
                diesel::delete(
                    crate::schema::$table::table
                        .filter(crate::schema::$table::$parent_col.eq(parent_id))
                        .filter(crate::schema::$table::$ident_col.eq_any(&to_remove)),
                )
                .execute(conn)?;
            }

            // Insert new
            let to_add: Vec<&$insertable> = children
                .iter()
                .filter(|c| !existing_ids.contains(&c.$ident_col))
                .collect();
            for child in to_add {
                diesel::insert_into(crate::schema::$table::table)
                    .values(child)
                    .execute(conn)?;
            }
            Ok(())
        }
    };
}
