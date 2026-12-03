use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use super::{AppState, MIGRATOR, router};
use crate::auth::{Role, Username, set_password};

const PASSWORD: &str = "test ledger credentials";

#[test]
fn usernames_require_a_short_ascii_identifier() {
    assert!(Username::parse("  Shared_User  ").is_ok());
    for username in ["", "a", ".admin", "bad name", "名前"] {
        assert!(Username::parse(username).is_err(), "accepted {username:?}");
    }
}

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = if let Some(payload) = payload {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(payload.to_string())
    } else {
        Body::empty()
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)))
    };
    (status, body)
}

async fn post(
    app: &Router,
    path: &str,
    token: Option<&str>,
    payload: Value,
) -> (StatusCode, Value) {
    request(app, Method::POST, path, token, Some(payload)).await
}

fn field<'a>(body: &'a Value, key: &str) -> &'a str {
    body[key]
        .as_str()
        .unwrap_or_else(|| panic!("missing string {key} in {body}"))
}

async fn created(app: &Router, path: &str, token: &str, payload: Value) -> Value {
    let (status, body) = post(app, path, Some(token), payload).await;
    assert_eq!(status, StatusCode::CREATED, "{path}: {body}");
    body
}

async fn sign_in(app: &Router, username: &str, password: &str) -> Value {
    let (status, body) = post(
        app,
        "/api/auth/login",
        None,
        json!({"username": username, "password": password}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login failed: {body}");
    body
}

#[tokio::test]
#[ignore = "requires an empty, disposable TEST_DATABASE_URL"]
async fn split_expense_and_repayment_through_the_api() {
    let database_url =
        std::env::var("TEST_DATABASE_URL").expect("set a disposable TEST_DATABASE_URL");
    let pool = PgPool::connect(&database_url).await.unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(database.starts_with("glasgow_test_") || database == "glasgow_ledger_test");
    let empty: bool = sqlx::query_scalar("SELECT to_regclass('public.expense_group') IS NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(empty, "integration test requires a fresh database");
    MIGRATOR.run(&pool).await.unwrap();
    let admin_name = Username::parse("administrator").unwrap();
    let shared_name = Username::parse("shared_user").unwrap();
    set_password(&pool, Role::Admin, &admin_name, PASSWORD.into())
        .await
        .unwrap();
    set_password(&pool, Role::User, &shared_name, PASSWORD.into())
        .await
        .unwrap();
    let app = router(AppState::new(pool.clone()).unwrap());

    assert_eq!(
        request(&app, Method::GET, "/health", None, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, Method::GET, "/api/groups", None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let admin_session = sign_in(&app, "administrator", PASSWORD).await;
    let shared_session = sign_in(&app, "  SHARED_USER  ", PASSWORD).await;
    let admin = field(&admin_session, "token");
    let shared = field(&shared_session, "token");
    assert_eq!(admin_session["role"], "admin");
    assert_eq!(shared_session["role"], "user");
    assert_eq!(
        post(
            &app,
            "/api/groups",
            Some(shared),
            json!({"name":"Forbidden"})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    let group = created(&app, "/api/groups", admin, json!({"name":"Dinner club"})).await;
    let other_group = created(&app, "/api/groups", admin, json!({"name":"Other group"})).await;
    let (status, groups) = request(&app, Method::GET, "/api/groups", Some(shared), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(groups.as_array().unwrap().len(), 2);
    assert!(
        groups
            .as_array()
            .unwrap()
            .iter()
            .all(|group| group["all_settled"] == true)
    );
    let base = format!("/api/groups/{}", field(&group, "id"));
    let other_base = format!("/api/groups/{}", field(&other_group, "id"));
    let participants = format!("{base}/participants");
    let expenses = format!("{base}/expenses");
    let transfers = format!("{base}/transfers");
    let balances = format!("{base}/balances");

    assert_eq!(
        post(
            &app,
            &participants,
            Some(shared),
            json!({"name":"Forbidden"})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let jamie = created(&app, &participants, admin, json!({"name":"Jamie"})).await;
    let alex = created(&app, &participants, admin, json!({"name":"Alex"})).await;
    let outsider = created(
        &app,
        &format!("{other_base}/participants"),
        admin,
        json!({"name":"Alex"}),
    )
    .await;
    let jamie = field(&jamie, "id");
    let alex = field(&alex, "id");
    let outsider = field(&outsider, "id");
    assert_eq!(
        request(&app, Method::GET, &participants, Some(shared), None)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        request(&app, Method::GET, "/api/currencies", Some(shared), None)
            .await
            .1
            .as_array()
            .unwrap()
            .contains(&json!("JPY"))
    );

    let item = |price, split: Vec<&str>| json!({"name":"Dinner", "quantity":1, "price":price, "participant_ids":split});
    let expense = |items| json!({"name":"Dinner", "date":"2026-12-04", "currency":"CAD", "paid_by":jamie, "items":items});
    let bad = expense(vec![
        item("60", vec![jamie, alex]),
        item("5", vec![outsider]),
    ]);
    assert_eq!(
        post(&app, &expenses, Some(shared), bad).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public.purchase")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    let saved = created(
        &app,
        &expenses,
        shared,
        expense(vec![item("60", vec![jamie, alex])]),
    )
    .await;
    assert_eq!(saved["total_amount"], "60.00000000");

    let (_, unpaid) = request(&app, Method::GET, &balances, Some(shared), None).await;
    assert_eq!(unpaid["all_settled"], false);
    let amounts = unpaid["balances"].as_array().unwrap();
    assert!(
        amounts
            .iter()
            .any(|row| row["participant_id"] == alex && row["balance"] == "-30.00000000")
    );
    let (_, isolated) = request(
        &app,
        Method::GET,
        &format!("{other_base}/balances"),
        Some(shared),
        None,
    )
    .await;
    assert_eq!(isolated["balances"], json!([]));

    let transfer = |amount| json!({"from_participant_id":alex, "to_participant_id":jamie, "currency":"CAD", "date":"2026-12-04", "amount":amount});
    created(&app, &transfers, shared, transfer("29.99")).await;
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .1["all_settled"],
        false
    );
    created(&app, &transfers, shared, transfer("0.01")).await;
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .1["all_settled"],
        true
    );
    let group_id = Uuid::parse_str(field(&group, "id")).unwrap();
    sqlx::query("UPDATE public.expense_group SET archived_at = now() WHERE id = $1")
        .bind(group_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        post(
            &app,
            &expenses,
            Some(shared),
            expense(vec![item("1", vec![jamie])])
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .0,
        StatusCode::OK
    );

    assert_eq!(
        request(&app, Method::POST, "/api/auth/logout", Some(shared), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, Method::GET, "/api/groups", Some(shared), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    set_password(
        &pool,
        Role::Admin,
        &admin_name,
        "replacement test password".into(),
    )
    .await
    .unwrap();
    assert_eq!(
        request(&app, Method::GET, "/api/groups", Some(admin), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    sign_in(&app, "administrator", "replacement test password").await;

    for _ in 0..5 {
        assert_eq!(
            post(
                &app,
                "/api/auth/login",
                None,
                json!({"username":"unknown_user", "password":PASSWORD})
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post(
            &app,
            "/api/auth/login",
            None,
            json!({"username":"unknown_user", "password":PASSWORD})
        )
        .await
        .0,
        StatusCode::TOO_MANY_REQUESTS
    );
}
