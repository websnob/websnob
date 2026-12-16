use chrono::{DateTime, NaiveDate, Utc};
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use websnob::date_ext::NaiveDateExt;

use crate::schema;

#[derive(Queryable, Selectable, Identifiable, Serialize)]
#[diesel(table_name = crate::schema::items)]
#[diesel(check_for_backend(diesel::pg::Pg))]
#[derive(Debug, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub name: String,
    pub valid_since: DateTime<Utc>,
    pub valid_until: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

fn capitalized(value: &str, _ctx: &()) -> garde::Result {
    if value.starts_with(char::is_uppercase) {
        Ok(())
    } else {
        Err(garde::Error::new("must start with a capital letter"))
    }
}

#[derive(Insertable)]
#[diesel(table_name = crate::schema::items)]
pub struct NewItem {
    pub name: String,
    pub valid_since: DateTime<Utc>,
    pub valid_until: DateTime<Utc>,
}

#[derive(AsChangeset)]
#[diesel(table_name = crate::schema::items)]
pub struct UpdateItem {
    pub name: Option<String>,
    pub valid_since: Option<DateTime<Utc>>,
    pub valid_until: Option<DateTime<Utc>>,
}

#[derive(Deserialize, garde::Validate)]
pub struct ItemForm {
    #[garde(length(max = 50), custom(capitalized))]
    pub name: String,
    #[garde(skip)]
    pub valid_since: NaiveDate,
    #[garde(skip)]
    pub valid_until: NaiveDate,
}

#[derive(Deserialize, garde::Validate)]
pub struct UpdateItemForm {
    #[garde(inner(length(max = 50), custom(capitalized)))]
    pub name: Option<String>,
    #[garde(skip)]
    #[serde(default)]
    pub valid_since: Option<NaiveDate>,
    #[garde(skip)]
    #[serde(default)]
    pub valid_until: Option<NaiveDate>,
}

// Items have no time zone of their own, so their days are UTC days.
fn _start_of_utc_day(date: NaiveDate) -> DateTime<Utc> {
    date.start_of_day_in(chrono_tz::UTC).with_timezone(&Utc)
}

impl ItemForm {
    pub fn into_new(self) -> NewItem {
        NewItem {
            name: self.name,
            valid_since: _start_of_utc_day(self.valid_since),
            valid_until: _start_of_utc_day(self.valid_until),
        }
    }
}

impl UpdateItemForm {
    pub fn into_update(self) -> UpdateItem {
        UpdateItem {
            name: self.name,
            valid_since: self.valid_since.map(_start_of_utc_day),
            valid_until: self.valid_until.map(_start_of_utc_day),
        }
    }
}

impl Default for NewItem {
    fn default() -> Self {
        let now = websnob::clock::now();
        Self {
            name: "Test Item".into(),
            valid_since: now,
            valid_until: now,
        }
    }
}

impl NewItem {
    pub fn create(self, conn: &mut PgConnection) -> QueryResult<Item> {
        diesel::insert_into(schema::items::table)
            .values(&self)
            .get_result::<Item>(conn)
    }
}
