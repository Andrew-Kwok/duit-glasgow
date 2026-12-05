use axum::{
    Router,
    body::{Body, to_bytes},
    extract::connect_info::MockConnectInfo,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::postgres::PgConnectOptions;
use std::net::{IpAddr, SocketAddr};
use tower::ServiceExt;

use super::{AppState, MIGRATOR, connect_pool, parse_bind_address, router};
use crate::auth::{Role, Username, client_ip, set_password};

const PASSWORD: &str = "test ledger credentials";

#[test]
fn usernames_require_a_short_ascii_identifier() {
    assert!(Username::parse("  Shared_User  ").is_ok());
    for username in ["", "a", ".admin", "bad name", "名前"] {
        assert!(Username::parse(username).is_err(), "accepted {username:?}");
    }
}

#[test]
fn accepts_only_loopback_listeners() {
    for address in ["127.0.0.1:8080", "[::1]:8080"] {
        assert!(parse_bind_address(address).is_ok(), "rejected {address}");
    }
    for address in ["0.0.0.0:8080", "[::]:8080", "192.168.1.2:8080"] {
        assert!(parse_bind_address(address).is_err(), "accepted {address}");
    }
}

#[test]
fn trusts_client_ip_only_from_an_enabled_local_proxy() {
    let local: SocketAddr = "127.0.0.1:8080".parse().unwrap();
    let remote: SocketAddr = "192.0.2.1:8080".parse().unwrap();
    let forwarded: IpAddr = "192.0.2.2".parse().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("x-real-ip", HeaderValue::from_static("192.0.2.2"));
    assert_eq!(client_ip(local, &headers, true), forwarded);
    assert_eq!(client_ip(local, &headers, false), local.ip());
    assert_eq!(client_ip(remote, &headers, true), remote.ip());
    headers.insert(
        "x-real-ip",
        HeaderValue::from_static("192.0.2.2, 192.0.2.3"),
    );
    assert_eq!(client_ip(local, &headers, true), local.ip());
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

async fn verify_equal_splits(app: &Router, base: &str, admin: &str, payer: &str) {
    let mut participants = Vec::new();
    for name in ["Akira", "Haru", "Yuki"] {
        let participant = created(
            app,
            &format!("{base}/participants"),
            admin,
            json!({"name": name}),
        )
        .await;
        participants.push(field(&participant, "id").to_owned());
    }

    let expenses = format!("{base}/expenses");
    let balances = format!("{base}/balances");
    let item = |price| json!({"name":"Dinner", "quantity":1, "price":price, "participant_ids":participants});
    let yen = created(
        app,
        &expenses,
        admin,
        json!({
            "name":"Dinner", "date":"2026-12-04", "currency":"JPY", "paid_by":payer,
            "items":[item("300000000"), item("1")]
        }),
    )
    .await;
    assert_eq!(yen["total_amount"], "300000001.00000000");
    let cents = created(
        app,
        &expenses,
        admin,
        json!({
            "name":"Dinner", "date":"2026-12-04", "currency":"CAD", "paid_by":payer,
            "items":[item("0.005")]
        }),
    )
    .await;
    assert_eq!(cents["total_amount"], "0.01000000");

    let (status, details) = request(
        app,
        Method::GET,
        &format!("{expenses}/{}", field(&cents, "id")),
        Some(admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(details[0]["total"], cents["total_amount"]);

    let (status, spending) = request(
        app,
        Method::GET,
        &format!("{base}/spending"),
        Some(admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        spending
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["participant_id"] == participants[0]
                && row["currency"] == "CAD"
                && row["amount"] == "0.01000000")
    );

    let (status, body) = request(app, Method::GET, &balances, Some(admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let balances = body["balances"].as_array().unwrap();
    let balance = |participant: &str, currency: &str| {
        let row = balances
            .iter()
            .find(|row| row["participant_id"] == participant && row["currency"] == currency)
            .unwrap();
        field(row, "balance")
    };
    assert_eq!(balance(payer, "JPY"), "300000001.00000000");
    assert_eq!(balance(&participants[0], "JPY"), "-100000001.00000000");
    assert_eq!(balance(&participants[1], "JPY"), "-100000000.00000000");
    assert_eq!(balance(&participants[2], "JPY"), "-100000000.00000000");
    assert_eq!(balance(payer, "CAD"), "0.01000000");
    assert_eq!(balance(&participants[0], "CAD"), "-0.01000000");
    assert_eq!(balance(&participants[1], "CAD"), "0.00000000");
    assert_eq!(balance(&participants[2], "CAD"), "0.00000000");
}

async fn exhaust_login_limit(app: &Router, username: &str) {
    let login = || json!({"username":username, "password":"incorrect password"});
    for _ in 0..5 {
        assert_eq!(
            post(app, "/api/auth/login", None, login()).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post(app, "/api/auth/login", None, login()).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
#[ignore = "requires an empty, disposable TEST_DATABASE_URL"]
async fn split_expense_and_repayment_through_the_api() {
    let database_url =
        std::env::var("TEST_DATABASE_URL").expect("set a disposable TEST_DATABASE_URL");
    let options: PgConnectOptions = database_url.parse().unwrap();
    let pool = connect_pool(options.options([("search_path", "pg_catalog")]))
        .await
        .unwrap();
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
    let router = router(AppState::new(pool.clone(), false).unwrap());
    let app = router
        .clone()
        .layer(MockConnectInfo(SocketAddr::from(([192, 0, 2, 1], 1234))));
    let other_client = router.layer(MockConnectInfo(SocketAddr::from(([192, 0, 2, 2], 1234))));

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
        request(&app, Method::GET, "/api/auth/session", Some(shared), None).await,
        (StatusCode::OK, json!({"role":"user"}))
    );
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
    verify_equal_splits(&app, &other_base, admin, outsider).await;

    let transfer = |amount| json!({"from_participant_id":alex, "to_participant_id":jamie, "currency":"CAD", "date":"2026-12-04", "amount":amount});
    created(&app, &transfers, shared, transfer("29.99")).await;
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .1["all_settled"],
        false
    );
    let mut converted = transfer("0.01");
    converted["sent_amount"] = json!("6");
    converted["sent_currency"] = json!("JPY");
    let converted = created(&app, &transfers, shared, converted).await;
    let converted_path = format!("{transfers}/{}", field(&converted, "id"));
    let (_, settled) = request(&app, Method::GET, &balances, Some(shared), None).await;
    assert_eq!(settled["all_settled"], true);
    assert!(
        settled["balances"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["currency"] == "CAD")
    );
    let (_, spending) = request(
        &app,
        Method::GET,
        &format!("{base}/spending"),
        Some(shared),
        None,
    )
    .await;
    assert_eq!(spending.as_array().unwrap().len(), 2);
    assert!(
        spending
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["amount"] == "30.00000000")
    );
    let feed = format!("{base}/transactions?kind=transfer&limit=1");
    let (_, first) = request(&app, Method::GET, &feed, Some(shared), None).await;
    assert_eq!(first["transactions"].as_array().unwrap().len(), 1);
    assert_eq!(first["transactions"][0]["sent_currency"], "JPY");
    assert_eq!(first["has_next"], true);
    let (_, second) = request(
        &app,
        Method::GET,
        &format!("{feed}&page=2"),
        Some(shared),
        None,
    )
    .await;
    assert_eq!(second["transactions"][0]["sent_currency"], Value::Null);
    assert_eq!(second["has_next"], false);
    let (_, preferences) = request(
        &app,
        Method::GET,
        &format!("{base}/currency-preferences"),
        Some(shared),
        None,
    )
    .await;
    assert_eq!(
        preferences,
        json!({"expense":["CAD"],"transfer":["JPY","CAD"]})
    );
    let (_, detail) = request(
        &app,
        Method::GET,
        &format!("{expenses}/{}", field(&saved, "id")),
        Some(shared),
        None,
    )
    .await;
    assert_eq!(detail[0]["participants"], json!(["Alex", "Jamie"]));

    let archive = format!("{base}/archive");
    let confirmation = json!({"name":"Dinner club"});
    assert_eq!(
        request(
            &app,
            Method::DELETE,
            &base,
            Some(admin),
            Some(confirmation.clone())
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(&app, Method::POST, &archive, Some(shared), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&app, Method::POST, &archive, Some(admin), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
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
        request(&app, Method::DELETE, &converted_path, Some(shared), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(&app, Method::DELETE, &archive, Some(admin), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, Method::DELETE, &converted_path, Some(shared), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .1["all_settled"],
        false
    );
    request(&app, Method::POST, &archive, Some(admin), None).await;
    assert_eq!(
        request(
            &app,
            Method::DELETE,
            &base,
            Some(shared),
            Some(confirmation.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            Method::DELETE,
            &base,
            Some(admin),
            Some(json!({"name":"Wrong group"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(&app, Method::DELETE, &base, Some(admin), Some(confirmation))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, Method::GET, &balances, Some(shared), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            Method::GET,
            &format!("{other_base}/balances"),
            Some(admin),
            None
        )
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

    exhaust_login_limit(&app, "unknown_user").await;
    exhaust_login_limit(&app, "shared_user").await;
    let account_bucket: String = sqlx::query_scalar(
        "SELECT account_id::text FROM auth.credential WHERE username = 'shared_user'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let scheduled = sqlx::query(
        "UPDATE auth.login_attempt SET next_check_at = now() + interval '1 hour'
         WHERE bucket = $1 AND next_check_at IS NOT NULL",
    )
    .bind(&account_bucket)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(scheduled.rows_affected(), 1);
    for _ in 0..5 {
        assert_eq!(
            post(
                &other_client,
                "/api/auth/login",
                None,
                json!({"username":"shared_user", "password":PASSWORD}),
            )
            .await
            .0,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    sqlx::query("UPDATE auth.login_attempt SET next_check_at = now() WHERE bucket = $1")
        .bind(&account_bucket)
        .execute(&pool)
        .await
        .unwrap();
    sign_in(&other_client, "shared_user", PASSWORD).await;
}
