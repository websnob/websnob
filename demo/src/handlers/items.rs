use axum::{
    Json,
    extract::{Path, Query},
    response::{IntoResponse, Response},
};
use diesel::dsl::count_star;
use diesel::prelude::*;
use serde::Deserialize;
use serde_json::json;
use websnob::axum_extra::extract::cookie::CookieJar;

use crate::OrderWith;
use crate::app_error::AppError;
use crate::models::{Item, ItemForm, NewItem, UpdateItemForm, User};
use crate::schema::items as items_table;
use crate::schema::items::dsl::{items, name};
use crate::templates::Templates;
use websnob::auth::Auth;
use websnob::db::DbConn;
use websnob::flash::redirect_with_flash;
use websnob::json_or_form::JsonOrForm;
use websnob::paginate::Pagination;

websnob::impl_order_with!(items_table, id, "name" => name, "id" => id);

#[derive(Deserialize)]
pub struct IndexParams {
    #[serde(default = "websnob::one")]
    page: i64,
    #[serde(default)]
    search: String,
    #[serde(default)]
    desc: bool,
    #[serde(default)]
    sort: String,
}

pub fn create(
    jar: CookieJar,
    auth: Auth<User>,
    mut conn: DbConn,
    JsonOrForm(form): JsonOrForm<ItemForm>,
) -> Result<Response, AppError> {
    let new_item = form.into_new();
    auth.permit(&new_item)?;
    diesel::insert_into(items).values(&new_item).get_result::<Item>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/items", "Item created."))
}

pub fn index(
    Query(params): Query<IndexParams>,
    auth: Auth<User>,
    templates: Templates,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    let filter = name.ilike(format!("%{}%", params.search));

    let total: i64 = items.filter(filter.clone()).select(count_star()).first(&mut *conn)?;
    let pagination = Pagination::new(params.page, total, 10);

    let result = items
        .into_boxed()
        .filter(filter)
        .offset(pagination.offset())
        .order_with(&params.sort, params.desc)
        .limit(pagination.per_page)
        .load::<Item>(&mut *conn)?;
    auth.permits(&result)?;

    Ok(templates.html(
        "items/index.html",
        json!({
            "items": result,
            "search": params.search,
            "desc": params.desc,
            "sort": params.sort,
            "pagination": pagination,
        }),
    ))
}

pub fn new(auth: Auth<User>, templates: Templates) -> Result<impl IntoResponse, AppError> {
    auth.permit(&NewItem::default())?;
    Ok(templates.html("items/new.html", &()))
}

pub fn edit(
    Path(item_id): Path<i64>,
    auth: Auth<User>,
    templates: Templates,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    let item = items.find(item_id).first::<Item>(&mut *conn)?;
    auth.permit(&item)?;
    Ok(templates.html("items/edit.html", json!({ "item": item })))
}

pub fn show(Path(item_id): Path<i64>, auth: Auth<User>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let item = items.find(item_id).first::<Item>(&mut *conn)?;
    auth.permit(&item)?;
    Ok(Json(item))
}

pub fn update(
    jar: CookieJar,
    Path(item_id): Path<i64>,
    auth: Auth<User>,
    mut conn: DbConn,
    JsonOrForm(form): JsonOrForm<UpdateItemForm>,
) -> Result<Response, AppError> {
    let item = items.find(item_id).first::<Item>(&mut *conn)?;
    auth.permit(&item)?;
    diesel::update(&item).set(&form.into_update()).get_result::<Item>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/items", format!("Item {} updated.", item_id)))
}

pub fn destroy(
    jar: CookieJar,
    Path(item_id): Path<i64>,
    auth: Auth<User>,
    mut conn: DbConn,
) -> Result<Response, AppError> {
    let item = items.find(item_id).first::<Item>(&mut *conn)?;
    auth.permit(&item)?;
    diesel::delete(&item).get_result::<Item>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/items", format!("Item {} deleted.", item_id)))
}

#[cfg(test)]
mod tests {
    use diesel::prelude::*;

    use crate::models::{Item, NewItem};
    use crate::schema;
    use crate::test_config::TestApp;

    /*
     * [Do not remove this comment]
     * Because of the uniqueness constraint on the name, we need to generate a random name for each
     * test run, otherwise PostgreSQL must wait for rollback of parallel tests, which causes a huge
     * slowdown in test performance (Would not happen if we did not seq and REPEATED the tests so
     * many times).
     **/
    fn create_item(app: &mut TestApp) -> Item {
        NewItem {
            name: format!("Item {}", rand::random::<u64>()),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap()
    }

    // 9 tests x 20 sequences x 278 repeats ~ 50,000 test runs
    const REPEATS: i32 = 1; //278;
    seq_macro::seq!(N in 0..1 {  // 20
        #[tokio::test]
        async fn test_new_create_success~N() {
            for _ in 0..REPEATS {
                let name = format!("Item {}", rand::random::<u64>());
                let mut app = TestApp::new().await;

                app.login("user")
                   .get("/items/new").await
                   .fill_input("name", &name)
                   .fill_input("valid_since", "2025-01-01")
                   .fill_input("valid_until", "2025-01-02")
                   .click_button("Create").await;

                assert_eq!(app.status(), 200);
                assert!(app.has_text("Item created."));

                let item = schema::items::table
                    .filter(schema::items::name.eq(&name))
                    .first::<Item>(&mut *app.conn()).unwrap();
                assert_eq!(item.name, name);
            }
        }

        #[tokio::test]
        async fn test_edit_update_success~N() {
            for _ in 0..REPEATS {
                let mut app = TestApp::new().await;
                let item = create_item(&mut app);
                let new_name = format!("Item {}", rand::random::<u64>());

                app.login("user")
                    .get(&format!("/items/{}/edit", item.id)).await
                    .fill_input("name", &new_name)
                    .click_button("Update").await;

                assert_eq!(app.status(), 200);
                assert!(app.has_text(&format!("Item {} updated.", item.id)));

                let updated = schema::items::table
                    .find(item.id)
                    .first::<Item>(&mut *app.conn()).unwrap();
                assert_eq!(updated.name, new_name);
            }
        }

        #[tokio::test]
        async fn test_index~N() {
            for _ in 0..REPEATS {
                let mut app = TestApp::new().await;
                let a = create_item(&mut app);
                let b = create_item(&mut app);
                app.login("user").get(&"/items").await;
                assert_eq!(app.status(), 200);
                assert!(app.has_text(&a.name));
                assert!(app.has_text(&b.name));
            }
        }


        #[tokio::test]
        async fn test_show~N() {
            for _ in 0..REPEATS {
                let mut app = TestApp::new().await;
                let item = create_item(&mut app);
                app.login("user").get(&format!("/items/{}", item.id)).await;
                assert_eq!(app.status(), 200);
                assert!(app.has_text(&item.name));
            }
        }

        #[tokio::test]
        async fn test_index_destroy~N() {
            for _ in 0..REPEATS {
                let mut app = TestApp::new().await;
                let item = create_item(&mut app);
                app.login("user").get(&"/items").await;
                assert!(app.has_text(&item.name));
                app.click_button("Delete").await;
                assert_eq!(app.status(), 200);
                assert!(app.has_text(&format!("Item {} deleted.", item.id)));
                let count: i64 = schema::items::table
                    .filter(schema::items::id.eq(item.id))
                    .count()
                    .get_result(&mut *app.conn()).unwrap();
                assert_eq!(count, 0);
            }
        }

        #[tokio::test]
        async fn test_duplicate_name~N() {
            for _ in 0..REPEATS {
                create_and_update_failure(
                    |app| {
                        let other = create_item(app);
                        app.fill_input("name", &other.name)
                    },
                    "Name has already been taken",
                ).await;
            };
        }

        #[tokio::test]
        async fn test_valid_until_before_valid_since~N() {
            for _ in 0..REPEATS {
                create_and_update_failure(
                    |app| app.fill_input("valid_until", "2024-01-01")
                              .fill_input("valid_since", "2024-01-02"),
                    "`Valid Until` must be greater than or equal to `Valid Since`",
                ).await;
            };
        }

        #[tokio::test]
        async fn test_name_too_long~N() {
            for _ in 0..REPEATS {
                create_and_update_failure(
                    |app| app.fill_input("name", &"A".repeat(51)),
                    "length is greater than 50",
                ).await;
            }
        }

        #[tokio::test]
        async fn test_uncapitalized_name~N() {
            for _ in 0..REPEATS {
                create_and_update_failure(
                    |app| app.fill_input("name", "uncapitalized name"),
                    "must start with a capital letter",
                ).await;
            }
        }
    });

    async fn create_and_update_failure<F>(f: F, message: &str)
    where
        F: Fn(&mut TestApp) -> &mut TestApp,
    {
        create_failure(&f, message).await;
        update_failure(&f, message).await;
    }

    async fn create_failure<F>(f: F, message: &str)
    where
        F: FnOnce(&mut TestApp) -> &mut TestApp,
    {
        let mut app = TestApp::new().await;
        app.login("user")
            .get("/items/new")
            .await
            .fill_input("name", &format!("Item {}", rand::random::<u64>()))
            .fill_input("valid_since", "2025-01-01")
            .fill_input("valid_until", "2025-01-02");

        f(&mut app);
        app.click_button("Create").await;

        assert_eq!(app.status(), 422, "expected 422");
        assert_eq!(app.json()["errors"][0]["message"], message);
    }

    async fn update_failure<F>(f: F, message: &str)
    where
        F: FnOnce(&mut TestApp) -> &mut TestApp,
    {
        let mut app = TestApp::new().await;
        let item = create_item(&mut app);
        app.login("user").get(&format!("/items/{}/edit", item.id)).await;

        f(&mut app);
        app.click_button("Update").await;

        assert_eq!(app.status(), 422, "expected 422");
        assert_eq!(app.json()["errors"][0]["message"], message);
    }

    #[tokio::test]
    async fn test_index_order_by_name() {
        let mut app = TestApp::new().await;

        // Insert in non-alphabetical order
        NewItem {
            name: "Bbb".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();
        NewItem {
            name: "Aaa".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();
        NewItem {
            name: "Ccc".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();

        // ascending
        app.login("user").get("/items?sort=name").await;
        assert_eq!(app.status(), 200);
        let text = app.text();
        let pos_a = text.find("Aaa").expect("Aaa not found");
        let pos_b = text.find("Bbb").expect("Bbb not found");
        let pos_c = text.find("Ccc").expect("Ccc not found");
        assert!(pos_a < pos_b && pos_b < pos_c, "expected ascending order: A < B < C");

        // descending
        app.get("/items?sort=name&desc=true").await;
        assert_eq!(app.status(), 200);
        let text = app.text();
        let pos_a = text.find("Aaa").expect("Aaa not found");
        let pos_b = text.find("Bbb").expect("Bbb not found");
        let pos_c = text.find("Ccc").expect("Ccc not found");
        assert!(pos_c < pos_b && pos_b < pos_a, "expected descending order: C < B < A");
    }

    #[tokio::test]
    async fn test_index_search() {
        let mut app = TestApp::new().await;

        NewItem {
            name: "Apple".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();
        NewItem {
            name: "Banana".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();
        NewItem {
            name: "Apricot".into(),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();

        app.login("user").get("/items?search=ap").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("Apple"));
        assert!(app.has_text("Apricot"));
        assert!(!app.has_text("Banana"));
    }

    #[tokio::test]
    async fn test_index_empty() {
        let mut app = TestApp::new().await;
        app.login("user").get(&format!("/items?search=nothing+{}", rand::random::<u64>())).await;
        assert_eq!(app.status(), 200);
    }

    #[tokio::test]
    async fn test_index_pagination_keeps_search() {
        let mut app = TestApp::new().await;
        let suffix = rand::random::<u64>();
        let zebras: Vec<Item> = (0..12)
            .map(|i| {
                NewItem {
                    name: format!("Zebra {suffix} {i:02}"),
                    ..Default::default()
                }
                .create(&mut app.conn())
                .unwrap()
            })
            .collect();
        let other = NewItem {
            name: format!("Other {suffix}"),
            ..Default::default()
        }
        .create(&mut app.conn())
        .unwrap();

        app.login("user").get(&format!("/items?search=zebra+{suffix}&sort=name")).await;
        app.click_link("2").await;

        assert_eq!(app.status(), 200);
        assert!(app.has_text(&zebras[11].name));
        assert!(!app.has_text(&zebras[0].name));
        assert!(!app.has_text(&other.name));
    }

    #[tokio::test]
    async fn test_route_validation() {
        TestApp::validate_route("/items").await;
        TestApp::validate_route("/items/new").await;
        TestApp::validate_route("/items/1").await;
        TestApp::validate_route("/items/1/edit").await;
    }

    #[tokio::test]
    #[should_panic(expected = "No route for")]
    async fn test_route_validation_invalid_path() {
        TestApp::validate_route("/nonexistent").await;
    }
}
