#![allow(dead_code, unused_imports)]
use super::*;
use axum::{
    extract::{Path, Query, State},
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    http::StatusCode, response::{IntoResponse, Json, Response},
    routing::{delete, get, post, put},
    Router,
};
use forgedb_types::{Timestamp, Uuid};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
const PAGE_DEFAULT_LIMIT: usize = 50;
const PAGE_MAX_LIMIT: usize = 1000;
#[derive(serde::Serialize)]
struct __ListEnvelope<'a, T: serde::Serialize> {
    data: &'a [T],
    total: usize,
    limit: usize,
    offset: usize,
}
#[utoipa::path(
    get,
    path = "",
    tag = "User",
    params(
        (
            "limit" = Option<usize>,
            Query,
            description = "Max rows (clamped to [1, 1000]; default 50)"
        ),
        ("offset" = Option<usize>, Query, description = "Rows to skip (default 0)"),
        ("sort" = Option<String>, Query, description = "Field to sort by"),
        ("order" = Option<String>, Query, description = "asc | desc (default asc)"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        ),
    ),
    responses(
        (status = 200, description = "List all User", body = Vec<User>),
        (
            status = 400,
            description = "Unknown query parameter, unknown sort field or order, or non-numeric as_of"
        )
    )
)]
async fn list_user(
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__refusal) = __user_list_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    let mut qp = forgedb_query_params::QueryParams::from_map(params.clone());
    qp.pagination.limit = params
        .get("limit")
        .and_then(|__s| __s.parse::<usize>().ok())
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, PAGE_MAX_LIMIT);
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let (page, total) = match __as_of {
        Some(__w) => {
            let mut rows: Vec<super::User> = db
                .user
                .all_at(&forgedb_storage::Snapshot::new(__w))
                .into_iter()
                .filter(|r| user_event_matches(r, &params))
                .collect();
            user_apply_sort(&mut rows, &qp.sort);
            let total = rows.len();
            let page: Vec<super::User> = qp.pagination.apply(&rows).to_vec();
            (page, total)
        }
        None => {
            let __keep_all: bool = __user_is_unfiltered(&params);
            if __keep_all && qp.sort.is_none() {
                return db
                    .user
                    .__with_fast_page(
                        qp.pagination.offset,
                        qp.pagination.limit,
                        |__total: usize, __page: &[super::UserPageRef<'_>]| {
                            (
                                StatusCode::OK,
                                Json(__ListEnvelope {
                                    data: __page,
                                    total: __total,
                                    limit: qp.pagination.limit,
                                    offset: qp.pagination.offset,
                                }),
                            )
                                .into_response()
                        },
                    );
            }
            let __sel: Option<Vec<usize>> = if let Some(__v) = params.get("email") {
                db.user.__rows_by_email(__v)
            } else {
                None
            };
            return db
                .user
                .__with_page(
                    __sel,
                    |r| __keep_all || __user_scan_matches(r, &params),
                    |__scan: &mut Vec<super::UserScanRef<'_>>| {
                        __user_scan_sort(__scan, &qp.sort);
                    },
                    qp.pagination.offset,
                    qp.pagination.limit,
                    |__total: usize, __page: &[super::UserPageRef<'_>]| {
                        (
                            StatusCode::OK,
                            Json(__ListEnvelope {
                                data: __page,
                                total: __total,
                                limit: qp.pagination.limit,
                                offset: qp.pagination.offset,
                            }),
                        )
                            .into_response()
                    },
                );
        }
    };
    (
        StatusCode::OK,
        Json(__ListEnvelope {
            data: &page,
            total,
            limit: qp.pagination.limit,
            offset: qp.pagination.offset,
        }),
    )
        .into_response()
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "User",
    params(
        ("id" = String, Path, description = "User"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        )
    ),
    responses(
        (status = 200, description = "Get User by ID", body = User),
        (status = 404, description = "Not found")
    )
)]
async fn get_user(
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                .into_response();
        }
    };
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let __found = match __as_of {
        Some(__w) => db.user.get_at(&forgedb_storage::Snapshot::new(__w), key),
        None => db.user.get(key),
    };
    match __found {
        Some(record) => (StatusCode::OK, Json(record)).into_response(),
        None => {
            (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                .into_response()
        }
    }
}
#[utoipa::path(
    post,
    path = "",
    tag = "User",
    request_body = User,
    responses(
        (status = 201, description = "Create new User", body = User),
        (
            status = 409,
            description = "Integrity conflict (existing id / duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn create_user(
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let record = match serde_json::from_value::<super::User>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.create_user(record) {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id" : id.to_string() }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "User",
    params(("id" = String, Path, description = "User")),
    request_body = User,
    responses(
        (status = 200, description = "Replace User by ID", body = User),
        (status = 404, description = "Not found"),
        (
            status = 409,
            description = "Integrity conflict (duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn update_user(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let record = match serde_json::from_value::<super::User>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.update_user(key, record) {
        Ok(true) => (StatusCode::OK, Json(json!({ "id" : key.to_string() }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "User",
    params(("id" = String, Path, description = "User")),
    responses(
        (status = 204, description = "Delete User by ID"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Referenced by children (on_delete=restrict)")
    )
)]
async fn delete_user(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let mut db = db.write().await;
    match db.delete_user(key) {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::CONFLICT);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
fn user_apply_sort(
    rows: &mut Vec<super::User>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        "email" => rows.sort_by(|a, b| a.email.cmp(&b.email)),
        "created_at" => rows.sort_by(|a, b| a.created_at.cmp(&b.created_at)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn __user_list_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "limit",
        "offset",
        "sort",
        "order",
        "as_of",
        "id",
        "name",
        "email",
        "created_at",
    ];
    const __SORTABLE: &[&str] = &["id", "name", "email", "created_at"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if !__unknown.is_empty() {
        __unknown.sort_unstable();
        return Some(
            format!(
                "unknown query parameter `{}`; accepted parameters: {}", __unknown
                .join("`, `"), __ACCEPTED.join(", ")
            ),
        );
    }
    if let Some(__sort) = params.get("sort") {
        if __sort.contains(',') {
            return Some(
                format!(
                    "sort takes one field, got `{}`; sortable fields: {}", __sort,
                    __SORTABLE.join(", ")
                ),
            );
        }
        if !__SORTABLE.contains(&__sort.as_str()) {
            return Some(
                format!(
                    "unknown sort field `{}`; sortable fields: {}", __sort, __SORTABLE
                    .join(", ")
                ),
            );
        }
    }
    if let Some(__order) = params
        .get("order")
        .filter(|__o| forgedb_query_params::SortOrder::from_str(__o).is_none())
    {
        return Some(format!("unknown order `{}`; expected asc or desc", __order));
    }
    None
}
fn __user_is_unfiltered(params: &HashMap<String, String>) -> bool {
    if params.contains_key("id") {
        return false;
    }
    if params.contains_key("name") {
        return false;
    }
    if params.contains_key("email") {
        return false;
    }
    if params.contains_key("created_at") {
        return false;
    }
    true
}
fn __user_scan_matches(
    record: &super::UserScanRef<'_>,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("name") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.name == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("email") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.email == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("created_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.created_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn __user_scan_sort(
    rows: &mut Vec<super::UserScanRef<'_>>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        "email" => rows.sort_by(|a, b| a.email.cmp(&b.email)),
        "created_at" => rows.sort_by(|a, b| a.created_at.cmp(&b.created_at)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
#[utoipa::path(
    get,
    path = "",
    tag = "Post",
    params(
        (
            "limit" = Option<usize>,
            Query,
            description = "Max rows (clamped to [1, 1000]; default 50)"
        ),
        ("offset" = Option<usize>, Query, description = "Rows to skip (default 0)"),
        ("sort" = Option<String>, Query, description = "Field to sort by"),
        ("order" = Option<String>, Query, description = "asc | desc (default asc)"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        ),
    ),
    responses(
        (status = 200, description = "List all Post", body = Vec<Post>),
        (
            status = 400,
            description = "Unknown query parameter, unknown sort field or order, or non-numeric as_of"
        )
    )
)]
async fn list_post(
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__refusal) = __post_list_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    let mut qp = forgedb_query_params::QueryParams::from_map(params.clone());
    qp.pagination.limit = params
        .get("limit")
        .and_then(|__s| __s.parse::<usize>().ok())
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, PAGE_MAX_LIMIT);
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let (page, total) = match __as_of {
        Some(__w) => {
            let mut rows: Vec<super::Post> = db
                .post
                .all_at(&forgedb_storage::Snapshot::new(__w))
                .into_iter()
                .filter(|r| post_event_matches(r, &params))
                .collect();
            post_apply_sort(&mut rows, &qp.sort);
            let total = rows.len();
            let page: Vec<super::Post> = qp.pagination.apply(&rows).to_vec();
            (page, total)
        }
        None => {
            if params.get("projection").is_none() {
                let __keep_all: bool = __post_is_unfiltered(&params);
                if __keep_all && qp.sort.is_none() {
                    return db
                        .post
                        .__with_fast_page(
                            qp.pagination.offset,
                            qp.pagination.limit,
                            |__total: usize, __page: &[super::PostPageRef<'_>]| {
                                (
                                    StatusCode::OK,
                                    Json(__ListEnvelope {
                                        data: __page,
                                        total: __total,
                                        limit: qp.pagination.limit,
                                        offset: qp.pagination.offset,
                                    }),
                                )
                                    .into_response()
                            },
                        );
                }
                let __sel: Option<Vec<usize>> = if let Some(__v) = params.get("views") {
                    db.post.__rows_by_views(__v)
                } else {
                    None
                };
                return db
                    .post
                    .__with_page(
                        __sel,
                        |r| __keep_all || __post_scan_matches(r, &params),
                        |__scan: &mut Vec<super::PostScanRef<'_>>| {
                            __post_scan_sort(__scan, &qp.sort);
                        },
                        qp.pagination.offset,
                        qp.pagination.limit,
                        |__total: usize, __page: &[super::PostPageRef<'_>]| {
                            (
                                StatusCode::OK,
                                Json(__ListEnvelope {
                                    data: __page,
                                    total: __total,
                                    limit: qp.pagination.limit,
                                    offset: qp.pagination.offset,
                                }),
                            )
                                .into_response()
                        },
                    );
            }
            let __sel: Option<Vec<usize>> = if let Some(__v) = params.get("views") {
                db.post.__rows_by_views(__v)
            } else {
                None
            };
            let __keep_all: bool = __post_is_unfiltered(&params);
            let (total, __page_ids) = db
                .post
                .__with_scan(
                    __sel,
                    |r| __keep_all || __post_scan_matches(r, &params),
                    |__scan: &mut Vec<super::PostScanRef<'_>>| {
                        __post_scan_sort(__scan, &qp.sort);
                        let __total = __scan.len();
                        let __ids: Vec<_> = qp
                            .pagination
                            .apply(__scan)
                            .iter()
                            .map(|r| r.id)
                            .collect();
                        (__total, __ids)
                    },
                );
            let page: Vec<super::Post> = __page_ids
                .iter()
                .filter_map(|__id| db.post.get(*__id))
                .collect();
            (page, total)
        }
    };
    if let Some(__proj) = params.get("projection") {
        return match __proj.as_str() {
            "agg" => {
                let __data: Vec<super::PostAgg> = page
                    .iter()
                    .map(|r| super::PostAgg {
                        id: r.id.clone(),
                        views: r.views.clone(),
                        published: r.published.clone(),
                    })
                    .collect();
                (
                    StatusCode::OK,
                    Json(__ListEnvelope {
                        data: &__data,
                        total,
                        limit: qp.pagination.limit,
                        offset: qp.pagination.offset,
                    }),
                )
                    .into_response()
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    (
        StatusCode::OK,
        Json(__ListEnvelope {
            data: &page,
            total,
            limit: qp.pagination.limit,
            offset: qp.pagination.offset,
        }),
    )
        .into_response()
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Post",
    params(
        ("id" = String, Path, description = "Post"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        )
    ),
    responses(
        (status = 200, description = "Get Post by ID", body = Post),
        (status = 404, description = "Not found")
    )
)]
async fn get_post(
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__proj) = params.get("projection") {
        let key = match id.parse::<Uuid>() {
            Ok(key) => key,
            Err(_) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                    .into_response();
            }
        };
        let db = db.read().await;
        return match __proj.as_str() {
            "agg" => {
                match db.post.get_agg(key) {
                    Some(r) => (StatusCode::OK, Json(r)).into_response(),
                    None => {
                        (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                            .into_response()
                    }
                }
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                .into_response();
        }
    };
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let __found = match __as_of {
        Some(__w) => db.post.get_at(&forgedb_storage::Snapshot::new(__w), key),
        None => db.post.get(key),
    };
    match __found {
        Some(record) => (StatusCode::OK, Json(record)).into_response(),
        None => {
            (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                .into_response()
        }
    }
}
#[utoipa::path(
    post,
    path = "",
    tag = "Post",
    request_body = Post,
    responses(
        (status = 201, description = "Create new Post", body = Post),
        (
            status = 409,
            description = "Integrity conflict (existing id / duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn create_post(
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let record = match serde_json::from_value::<super::Post>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.create_post(record) {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id" : id.to_string() }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "Post",
    params(("id" = String, Path, description = "Post")),
    request_body = Post,
    responses(
        (status = 200, description = "Replace Post by ID", body = Post),
        (status = 404, description = "Not found"),
        (
            status = 409,
            description = "Integrity conflict (duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn update_post(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let record = match serde_json::from_value::<super::Post>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.update_post(key, record) {
        Ok(true) => (StatusCode::OK, Json(json!({ "id" : key.to_string() }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Post",
    params(("id" = String, Path, description = "Post")),
    responses(
        (status = 204, description = "Delete Post by ID"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Referenced by children (on_delete=restrict)")
    )
)]
async fn delete_post(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let mut db = db.write().await;
    match db.delete_post(key) {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::CONFLICT);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
fn post_apply_sort(
    rows: &mut Vec<super::Post>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "title" => rows.sort_by(|a, b| a.title.cmp(&b.title)),
        "views" => rows.sort_by(|a, b| a.views.cmp(&b.views)),
        "published" => rows.sort_by(|a, b| a.published.cmp(&b.published)),
        "created_at" => rows.sort_by(|a, b| a.created_at.cmp(&b.created_at)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn __post_list_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "limit",
        "offset",
        "sort",
        "order",
        "as_of",
        "projection",
        "id",
        "title",
        "views",
        "published",
        "created_at",
    ];
    const __SORTABLE: &[&str] = &["id", "title", "views", "published", "created_at"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if !__unknown.is_empty() {
        __unknown.sort_unstable();
        return Some(
            format!(
                "unknown query parameter `{}`; accepted parameters: {}", __unknown
                .join("`, `"), __ACCEPTED.join(", ")
            ),
        );
    }
    if let Some(__sort) = params.get("sort") {
        if __sort.contains(',') {
            return Some(
                format!(
                    "sort takes one field, got `{}`; sortable fields: {}", __sort,
                    __SORTABLE.join(", ")
                ),
            );
        }
        if !__SORTABLE.contains(&__sort.as_str()) {
            return Some(
                format!(
                    "unknown sort field `{}`; sortable fields: {}", __sort, __SORTABLE
                    .join(", ")
                ),
            );
        }
    }
    if let Some(__order) = params
        .get("order")
        .filter(|__o| forgedb_query_params::SortOrder::from_str(__o).is_none())
    {
        return Some(format!("unknown order `{}`; expected asc or desc", __order));
    }
    None
}
fn __post_is_unfiltered(params: &HashMap<String, String>) -> bool {
    if params.contains_key("id") {
        return false;
    }
    if params.contains_key("title") {
        return false;
    }
    if params.contains_key("views") {
        return false;
    }
    if params.contains_key("published") {
        return false;
    }
    if params.contains_key("created_at") {
        return false;
    }
    true
}
fn __post_scan_matches(
    record: &super::PostScanRef<'_>,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("title") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.title == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("views") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.views == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("published") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.published == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("created_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.created_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn __post_scan_sort(
    rows: &mut Vec<super::PostScanRef<'_>>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "title" => rows.sort_by(|a, b| a.title.cmp(&b.title)),
        "views" => rows.sort_by(|a, b| a.views.cmp(&b.views)),
        "published" => rows.sort_by(|a, b| a.published.cmp(&b.published)),
        "created_at" => rows.sort_by(|a, b| a.created_at.cmp(&b.created_at)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
#[utoipa::path(
    get,
    path = "",
    tag = "Tag",
    params(
        (
            "limit" = Option<usize>,
            Query,
            description = "Max rows (clamped to [1, 1000]; default 50)"
        ),
        ("offset" = Option<usize>, Query, description = "Rows to skip (default 0)"),
        ("sort" = Option<String>, Query, description = "Field to sort by"),
        ("order" = Option<String>, Query, description = "asc | desc (default asc)"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        ),
    ),
    responses(
        (status = 200, description = "List all Tag", body = Vec<Tag>),
        (
            status = 400,
            description = "Unknown query parameter, unknown sort field or order, or non-numeric as_of"
        )
    )
)]
async fn list_tag(
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__refusal) = __tag_list_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    let mut qp = forgedb_query_params::QueryParams::from_map(params.clone());
    qp.pagination.limit = params
        .get("limit")
        .and_then(|__s| __s.parse::<usize>().ok())
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, PAGE_MAX_LIMIT);
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let (page, total) = match __as_of {
        Some(__w) => {
            let mut rows: Vec<super::Tag> = db
                .tag
                .all_at(&forgedb_storage::Snapshot::new(__w))
                .into_iter()
                .filter(|r| tag_event_matches(r, &params))
                .collect();
            tag_apply_sort(&mut rows, &qp.sort);
            let total = rows.len();
            let page: Vec<super::Tag> = qp.pagination.apply(&rows).to_vec();
            (page, total)
        }
        None => {
            let __keep_all: bool = __tag_is_unfiltered(&params);
            if __keep_all && qp.sort.is_none() {
                return db
                    .tag
                    .__with_fast_page(
                        qp.pagination.offset,
                        qp.pagination.limit,
                        |__total: usize, __page: &[super::TagPageRef<'_>]| {
                            (
                                StatusCode::OK,
                                Json(__ListEnvelope {
                                    data: __page,
                                    total: __total,
                                    limit: qp.pagination.limit,
                                    offset: qp.pagination.offset,
                                }),
                            )
                                .into_response()
                        },
                    );
            }
            let __sel: Option<Vec<usize>> = if let Some(__v) = params.get("name") {
                db.tag.__rows_by_name(__v)
            } else {
                None
            };
            return db
                .tag
                .__with_page(
                    __sel,
                    |r| __keep_all || __tag_scan_matches(r, &params),
                    |__scan: &mut Vec<super::TagScanRef<'_>>| {
                        __tag_scan_sort(__scan, &qp.sort);
                    },
                    qp.pagination.offset,
                    qp.pagination.limit,
                    |__total: usize, __page: &[super::TagPageRef<'_>]| {
                        (
                            StatusCode::OK,
                            Json(__ListEnvelope {
                                data: __page,
                                total: __total,
                                limit: qp.pagination.limit,
                                offset: qp.pagination.offset,
                            }),
                        )
                            .into_response()
                    },
                );
        }
    };
    (
        StatusCode::OK,
        Json(__ListEnvelope {
            data: &page,
            total,
            limit: qp.pagination.limit,
            offset: qp.pagination.offset,
        }),
    )
        .into_response()
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Tag",
    params(
        ("id" = String, Path, description = "Tag"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        )
    ),
    responses(
        (status = 200, description = "Get Tag by ID", body = Tag),
        (status = 404, description = "Not found")
    )
)]
async fn get_tag(
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                .into_response();
        }
    };
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let __found = match __as_of {
        Some(__w) => db.tag.get_at(&forgedb_storage::Snapshot::new(__w), key),
        None => db.tag.get(key),
    };
    match __found {
        Some(record) => (StatusCode::OK, Json(record)).into_response(),
        None => {
            (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                .into_response()
        }
    }
}
#[utoipa::path(
    post,
    path = "",
    tag = "Tag",
    request_body = Tag,
    responses(
        (status = 201, description = "Create new Tag", body = Tag),
        (
            status = 409,
            description = "Integrity conflict (existing id / duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn create_tag(
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let record = match serde_json::from_value::<super::Tag>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.create_tag(record) {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id" : id.to_string() }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "Tag",
    params(("id" = String, Path, description = "Tag")),
    request_body = Tag,
    responses(
        (status = 200, description = "Replace Tag by ID", body = Tag),
        (status = 404, description = "Not found"),
        (
            status = 409,
            description = "Integrity conflict (duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn update_tag(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let record = match serde_json::from_value::<super::Tag>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.update_tag(key, record) {
        Ok(true) => (StatusCode::OK, Json(json!({ "id" : key.to_string() }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Tag",
    params(("id" = String, Path, description = "Tag")),
    responses(
        (status = 204, description = "Delete Tag by ID"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Referenced by children (on_delete=restrict)")
    )
)]
async fn delete_tag(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let mut db = db.write().await;
    match db.delete_tag(key) {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::CONFLICT);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
fn tag_apply_sort(
    rows: &mut Vec<super::Tag>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn __tag_list_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "limit",
        "offset",
        "sort",
        "order",
        "as_of",
        "id",
        "name",
    ];
    const __SORTABLE: &[&str] = &["id", "name"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if !__unknown.is_empty() {
        __unknown.sort_unstable();
        return Some(
            format!(
                "unknown query parameter `{}`; accepted parameters: {}", __unknown
                .join("`, `"), __ACCEPTED.join(", ")
            ),
        );
    }
    if let Some(__sort) = params.get("sort") {
        if __sort.contains(',') {
            return Some(
                format!(
                    "sort takes one field, got `{}`; sortable fields: {}", __sort,
                    __SORTABLE.join(", ")
                ),
            );
        }
        if !__SORTABLE.contains(&__sort.as_str()) {
            return Some(
                format!(
                    "unknown sort field `{}`; sortable fields: {}", __sort, __SORTABLE
                    .join(", ")
                ),
            );
        }
    }
    if let Some(__order) = params
        .get("order")
        .filter(|__o| forgedb_query_params::SortOrder::from_str(__o).is_none())
    {
        return Some(format!("unknown order `{}`; expected asc or desc", __order));
    }
    None
}
fn __tag_is_unfiltered(params: &HashMap<String, String>) -> bool {
    if params.contains_key("id") {
        return false;
    }
    if params.contains_key("name") {
        return false;
    }
    true
}
fn __tag_scan_matches(
    record: &super::TagScanRef<'_>,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("name") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.name == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn __tag_scan_sort(
    rows: &mut Vec<super::TagScanRef<'_>>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
#[utoipa::path(
    get,
    path = "",
    tag = "Metric",
    params(
        (
            "limit" = Option<usize>,
            Query,
            description = "Max rows (clamped to [1, 1000]; default 50)"
        ),
        ("offset" = Option<usize>, Query, description = "Rows to skip (default 0)"),
        ("sort" = Option<String>, Query, description = "Field to sort by"),
        ("order" = Option<String>, Query, description = "asc | desc (default asc)"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        ),
    ),
    responses(
        (status = 200, description = "List all Metric", body = Vec<Metric>),
        (
            status = 400,
            description = "Unknown query parameter, unknown sort field or order, or non-numeric as_of"
        )
    )
)]
async fn list_metric(
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__refusal) = __metric_list_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    let mut qp = forgedb_query_params::QueryParams::from_map(params.clone());
    qp.pagination.limit = params
        .get("limit")
        .and_then(|__s| __s.parse::<usize>().ok())
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, PAGE_MAX_LIMIT);
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let (page, total) = match __as_of {
        Some(__w) => {
            let mut rows: Vec<super::Metric> = db
                .metric
                .all_at(&forgedb_storage::Snapshot::new(__w))
                .into_iter()
                .filter(|r| metric_event_matches(r, &params))
                .collect();
            metric_apply_sort(&mut rows, &qp.sort);
            let total = rows.len();
            let page: Vec<super::Metric> = qp.pagination.apply(&rows).to_vec();
            (page, total)
        }
        None => {
            if params.get("projection").is_none() {
                let __keep_all: bool = __metric_is_unfiltered(&params);
                if __keep_all && qp.sort.is_none() {
                    return db
                        .metric
                        .__with_fast_page(
                            qp.pagination.offset,
                            qp.pagination.limit,
                            |__total: usize, __page: &[super::MetricPageRef<'_>]| {
                                (
                                    StatusCode::OK,
                                    Json(__ListEnvelope {
                                        data: __page,
                                        total: __total,
                                        limit: qp.pagination.limit,
                                        offset: qp.pagination.offset,
                                    }),
                                )
                                    .into_response()
                            },
                        );
                }
                let __sel: Option<Vec<usize>> = if let Some(__v) = params
                    .get("device_id")
                {
                    db.metric.__rows_by_device_id(__v)
                } else {
                    None
                };
                return db
                    .metric
                    .__with_page(
                        __sel,
                        |r| __keep_all || __metric_scan_matches(r, &params),
                        |__scan: &mut Vec<super::MetricScanRef<'_>>| {
                            __metric_scan_sort(__scan, &qp.sort);
                        },
                        qp.pagination.offset,
                        qp.pagination.limit,
                        |__total: usize, __page: &[super::MetricPageRef<'_>]| {
                            (
                                StatusCode::OK,
                                Json(__ListEnvelope {
                                    data: __page,
                                    total: __total,
                                    limit: qp.pagination.limit,
                                    offset: qp.pagination.offset,
                                }),
                            )
                                .into_response()
                        },
                    );
            }
            let __sel: Option<Vec<usize>> = if let Some(__v) = params.get("device_id") {
                db.metric.__rows_by_device_id(__v)
            } else {
                None
            };
            let __keep_all: bool = __metric_is_unfiltered(&params);
            let (total, __page_ids) = db
                .metric
                .__with_scan(
                    __sel,
                    |r| __keep_all || __metric_scan_matches(r, &params),
                    |__scan: &mut Vec<super::MetricScanRef<'_>>| {
                        __metric_scan_sort(__scan, &qp.sort);
                        let __total = __scan.len();
                        let __ids: Vec<_> = qp
                            .pagination
                            .apply(__scan)
                            .iter()
                            .map(|r| r.id)
                            .collect();
                        (__total, __ids)
                    },
                );
            let page: Vec<super::Metric> = __page_ids
                .iter()
                .filter_map(|__id| db.metric.get(*__id))
                .collect();
            (page, total)
        }
    };
    if let Some(__proj) = params.get("projection") {
        return match __proj.as_str() {
            "hot" => {
                let __data: Vec<super::MetricHot> = page
                    .iter()
                    .map(|r| super::MetricHot {
                        id: r.id.clone(),
                        cpu_pct: r.cpu_pct.clone(),
                        mem_pct: r.mem_pct.clone(),
                    })
                    .collect();
                (
                    StatusCode::OK,
                    Json(__ListEnvelope {
                        data: &__data,
                        total,
                        limit: qp.pagination.limit,
                        offset: qp.pagination.offset,
                    }),
                )
                    .into_response()
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    (
        StatusCode::OK,
        Json(__ListEnvelope {
            data: &page,
            total,
            limit: qp.pagination.limit,
            offset: qp.pagination.offset,
        }),
    )
        .into_response()
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Metric",
    params(
        ("id" = String, Path, description = "Metric"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        )
    ),
    responses(
        (status = 200, description = "Get Metric by ID", body = Metric),
        (status = 404, description = "Not found")
    )
)]
async fn get_metric(
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__proj) = params.get("projection") {
        let key = match id.parse::<Uuid>() {
            Ok(key) => key,
            Err(_) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                    .into_response();
            }
        };
        let db = db.read().await;
        return match __proj.as_str() {
            "hot" => {
                match db.metric.get_hot(key) {
                    Some(r) => (StatusCode::OK, Json(r)).into_response(),
                    None => {
                        (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                            .into_response()
                    }
                }
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                .into_response();
        }
    };
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let __found = match __as_of {
        Some(__w) => db.metric.get_at(&forgedb_storage::Snapshot::new(__w), key),
        None => db.metric.get(key),
    };
    match __found {
        Some(record) => (StatusCode::OK, Json(record)).into_response(),
        None => {
            (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                .into_response()
        }
    }
}
#[utoipa::path(
    post,
    path = "",
    tag = "Metric",
    request_body = Metric,
    responses(
        (status = 201, description = "Create new Metric", body = Metric),
        (
            status = 409,
            description = "Integrity conflict (existing id / duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn create_metric(
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let record = match serde_json::from_value::<super::Metric>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.create_metric(record) {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id" : id.to_string() }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "Metric",
    params(("id" = String, Path, description = "Metric")),
    request_body = Metric,
    responses(
        (status = 200, description = "Replace Metric by ID", body = Metric),
        (status = 404, description = "Not found"),
        (
            status = 409,
            description = "Integrity conflict (duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn update_metric(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let record = match serde_json::from_value::<super::Metric>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.update_metric(key, record) {
        Ok(true) => (StatusCode::OK, Json(json!({ "id" : key.to_string() }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Metric",
    params(("id" = String, Path, description = "Metric")),
    responses(
        (status = 204, description = "Delete Metric by ID"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Referenced by children (on_delete=restrict)")
    )
)]
async fn delete_metric(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let mut db = db.write().await;
    match db.delete_metric(key) {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::CONFLICT);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
fn metric_apply_sort(
    rows: &mut Vec<super::Metric>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "recorded_at" => rows.sort_by(|a, b| a.recorded_at.cmp(&b.recorded_at)),
        "device_id" => rows.sort_by(|a, b| a.device_id.cmp(&b.device_id)),
        "sample_seq" => rows.sort_by(|a, b| a.sample_seq.cmp(&b.sample_seq)),
        "region" => rows.sort_by(|a, b| a.region.cmp(&b.region)),
        "cpu_pct" => {
            rows.sort_by(|a, b| {
                a.cpu_pct.partial_cmp(&b.cpu_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "mem_pct" => {
            rows.sort_by(|a, b| {
                a.mem_pct.partial_cmp(&b.mem_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "disk_pct" => {
            rows.sort_by(|a, b| {
                a.disk_pct.partial_cmp(&b.disk_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "net_rx_bytes" => rows.sort_by(|a, b| a.net_rx_bytes.cmp(&b.net_rx_bytes)),
        "net_tx_bytes" => rows.sort_by(|a, b| a.net_tx_bytes.cmp(&b.net_tx_bytes)),
        "req_count" => rows.sort_by(|a, b| a.req_count.cmp(&b.req_count)),
        "err_count" => rows.sort_by(|a, b| a.err_count.cmp(&b.err_count)),
        "p50_micros" => rows.sort_by(|a, b| a.p50_micros.cmp(&b.p50_micros)),
        "p95_micros" => rows.sort_by(|a, b| a.p95_micros.cmp(&b.p95_micros)),
        "p99_micros" => rows.sort_by(|a, b| a.p99_micros.cmp(&b.p99_micros)),
        "queue_depth" => rows.sort_by(|a, b| a.queue_depth.cmp(&b.queue_depth)),
        "open_conns" => rows.sort_by(|a, b| a.open_conns.cmp(&b.open_conns)),
        "gc_pause_micros" => {
            rows.sort_by(|a, b| a.gc_pause_micros.cmp(&b.gc_pause_micros))
        }
        "uptime_secs" => rows.sort_by(|a, b| a.uptime_secs.cmp(&b.uptime_secs)),
        "temp_celsius" => {
            rows.sort_by(|a, b| {
                a.temp_celsius
                    .partial_cmp(&b.temp_celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "throttled" => rows.sort_by(|a, b| a.throttled.cmp(&b.throttled)),
        "healthy" => rows.sort_by(|a, b| a.healthy.cmp(&b.healthy)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn __metric_list_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "limit",
        "offset",
        "sort",
        "order",
        "as_of",
        "projection",
        "id",
        "recorded_at",
        "device_id",
        "sample_seq",
        "region",
        "cpu_pct",
        "mem_pct",
        "disk_pct",
        "net_rx_bytes",
        "net_tx_bytes",
        "req_count",
        "err_count",
        "p50_micros",
        "p95_micros",
        "p99_micros",
        "queue_depth",
        "open_conns",
        "gc_pause_micros",
        "uptime_secs",
        "temp_celsius",
        "throttled",
        "healthy",
    ];
    const __SORTABLE: &[&str] = &[
        "id",
        "recorded_at",
        "device_id",
        "sample_seq",
        "region",
        "cpu_pct",
        "mem_pct",
        "disk_pct",
        "net_rx_bytes",
        "net_tx_bytes",
        "req_count",
        "err_count",
        "p50_micros",
        "p95_micros",
        "p99_micros",
        "queue_depth",
        "open_conns",
        "gc_pause_micros",
        "uptime_secs",
        "temp_celsius",
        "throttled",
        "healthy",
    ];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if !__unknown.is_empty() {
        __unknown.sort_unstable();
        return Some(
            format!(
                "unknown query parameter `{}`; accepted parameters: {}", __unknown
                .join("`, `"), __ACCEPTED.join(", ")
            ),
        );
    }
    if let Some(__sort) = params.get("sort") {
        if __sort.contains(',') {
            return Some(
                format!(
                    "sort takes one field, got `{}`; sortable fields: {}", __sort,
                    __SORTABLE.join(", ")
                ),
            );
        }
        if !__SORTABLE.contains(&__sort.as_str()) {
            return Some(
                format!(
                    "unknown sort field `{}`; sortable fields: {}", __sort, __SORTABLE
                    .join(", ")
                ),
            );
        }
    }
    if let Some(__order) = params
        .get("order")
        .filter(|__o| forgedb_query_params::SortOrder::from_str(__o).is_none())
    {
        return Some(format!("unknown order `{}`; expected asc or desc", __order));
    }
    None
}
fn __metric_is_unfiltered(params: &HashMap<String, String>) -> bool {
    if params.contains_key("id") {
        return false;
    }
    if params.contains_key("recorded_at") {
        return false;
    }
    if params.contains_key("device_id") {
        return false;
    }
    if params.contains_key("sample_seq") {
        return false;
    }
    if params.contains_key("region") {
        return false;
    }
    if params.contains_key("cpu_pct") {
        return false;
    }
    if params.contains_key("mem_pct") {
        return false;
    }
    if params.contains_key("disk_pct") {
        return false;
    }
    if params.contains_key("net_rx_bytes") {
        return false;
    }
    if params.contains_key("net_tx_bytes") {
        return false;
    }
    if params.contains_key("req_count") {
        return false;
    }
    if params.contains_key("err_count") {
        return false;
    }
    if params.contains_key("p50_micros") {
        return false;
    }
    if params.contains_key("p95_micros") {
        return false;
    }
    if params.contains_key("p99_micros") {
        return false;
    }
    if params.contains_key("queue_depth") {
        return false;
    }
    if params.contains_key("open_conns") {
        return false;
    }
    if params.contains_key("gc_pause_micros") {
        return false;
    }
    if params.contains_key("uptime_secs") {
        return false;
    }
    if params.contains_key("temp_celsius") {
        return false;
    }
    if params.contains_key("throttled") {
        return false;
    }
    if params.contains_key("healthy") {
        return false;
    }
    true
}
fn __metric_scan_matches(
    record: &super::MetricScanRef<'_>,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("recorded_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.recorded_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("device_id") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.device_id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("sample_seq") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.sample_seq == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("region") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.region == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("cpu_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.cpu_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("mem_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.mem_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("disk_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.disk_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("net_rx_bytes") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.net_rx_bytes == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("net_tx_bytes") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.net_tx_bytes == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("req_count") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.req_count == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("err_count") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.err_count == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p50_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p50_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p95_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p95_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p99_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p99_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("queue_depth") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.queue_depth == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("open_conns") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.open_conns == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("gc_pause_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.gc_pause_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("uptime_secs") {
        let __ok = match want.parse::<i64>().ok() {
            Some(__w) => record.uptime_secs == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("temp_celsius") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.temp_celsius == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("throttled") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.throttled == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("healthy") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.healthy == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn __metric_scan_sort(
    rows: &mut Vec<super::MetricScanRef<'_>>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "recorded_at" => rows.sort_by(|a, b| a.recorded_at.cmp(&b.recorded_at)),
        "device_id" => rows.sort_by(|a, b| a.device_id.cmp(&b.device_id)),
        "sample_seq" => rows.sort_by(|a, b| a.sample_seq.cmp(&b.sample_seq)),
        "region" => rows.sort_by(|a, b| a.region.cmp(&b.region)),
        "cpu_pct" => {
            rows.sort_by(|a, b| {
                a.cpu_pct.partial_cmp(&b.cpu_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "mem_pct" => {
            rows.sort_by(|a, b| {
                a.mem_pct.partial_cmp(&b.mem_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "disk_pct" => {
            rows.sort_by(|a, b| {
                a.disk_pct.partial_cmp(&b.disk_pct).unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "net_rx_bytes" => rows.sort_by(|a, b| a.net_rx_bytes.cmp(&b.net_rx_bytes)),
        "net_tx_bytes" => rows.sort_by(|a, b| a.net_tx_bytes.cmp(&b.net_tx_bytes)),
        "req_count" => rows.sort_by(|a, b| a.req_count.cmp(&b.req_count)),
        "err_count" => rows.sort_by(|a, b| a.err_count.cmp(&b.err_count)),
        "p50_micros" => rows.sort_by(|a, b| a.p50_micros.cmp(&b.p50_micros)),
        "p95_micros" => rows.sort_by(|a, b| a.p95_micros.cmp(&b.p95_micros)),
        "p99_micros" => rows.sort_by(|a, b| a.p99_micros.cmp(&b.p99_micros)),
        "queue_depth" => rows.sort_by(|a, b| a.queue_depth.cmp(&b.queue_depth)),
        "open_conns" => rows.sort_by(|a, b| a.open_conns.cmp(&b.open_conns)),
        "gc_pause_micros" => {
            rows.sort_by(|a, b| a.gc_pause_micros.cmp(&b.gc_pause_micros))
        }
        "uptime_secs" => rows.sort_by(|a, b| a.uptime_secs.cmp(&b.uptime_secs)),
        "temp_celsius" => {
            rows.sort_by(|a, b| {
                a.temp_celsius
                    .partial_cmp(&b.temp_celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        }
        "throttled" => rows.sort_by(|a, b| a.throttled.cmp(&b.throttled)),
        "healthy" => rows.sort_by(|a, b| a.healthy.cmp(&b.healthy)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
#[utoipa::path(
    get,
    path = "",
    tag = "Doc",
    params(
        (
            "limit" = Option<usize>,
            Query,
            description = "Max rows (clamped to [1, 1000]; default 50)"
        ),
        ("offset" = Option<usize>, Query, description = "Rows to skip (default 0)"),
        ("sort" = Option<String>, Query, description = "Field to sort by"),
        ("order" = Option<String>, Query, description = "asc | desc (default asc)"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        ),
    ),
    responses(
        (status = 200, description = "List all Doc", body = Vec<Doc>),
        (
            status = 400,
            description = "Unknown query parameter, unknown sort field or order, or non-numeric as_of"
        )
    )
)]
async fn list_doc(
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__refusal) = __doc_list_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    let mut qp = forgedb_query_params::QueryParams::from_map(params.clone());
    qp.pagination.limit = params
        .get("limit")
        .and_then(|__s| __s.parse::<usize>().ok())
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, PAGE_MAX_LIMIT);
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let (page, total) = match __as_of {
        Some(__w) => {
            let mut rows: Vec<super::Doc> = db
                .doc
                .all_at(&forgedb_storage::Snapshot::new(__w))
                .into_iter()
                .filter(|r| doc_event_matches(r, &params))
                .collect();
            doc_apply_sort(&mut rows, &qp.sort);
            let total = rows.len();
            let page: Vec<super::Doc> = qp.pagination.apply(&rows).to_vec();
            (page, total)
        }
        None => {
            if params.get("projection").is_none() {
                let __keep_all: bool = __doc_is_unfiltered(&params);
                if __keep_all && qp.sort.is_none() {
                    return db
                        .doc
                        .__with_fast_page(
                            qp.pagination.offset,
                            qp.pagination.limit,
                            |__total: usize, __page: &[super::DocPageRef<'_>]| {
                                (
                                    StatusCode::OK,
                                    Json(__ListEnvelope {
                                        data: __page,
                                        total: __total,
                                        limit: qp.pagination.limit,
                                        offset: qp.pagination.offset,
                                    }),
                                )
                                    .into_response()
                            },
                        );
                }
                let __sel: Option<Vec<usize>> = None;
                return db
                    .doc
                    .__with_page(
                        __sel,
                        |r| __keep_all || __doc_scan_matches(r, &params),
                        |__scan: &mut Vec<super::DocScanRef<'_>>| {
                            __doc_scan_sort(__scan, &qp.sort);
                        },
                        qp.pagination.offset,
                        qp.pagination.limit,
                        |__total: usize, __page: &[super::DocPageRef<'_>]| {
                            (
                                StatusCode::OK,
                                Json(__ListEnvelope {
                                    data: __page,
                                    total: __total,
                                    limit: qp.pagination.limit,
                                    offset: qp.pagination.offset,
                                }),
                            )
                                .into_response()
                        },
                    );
            }
            let __sel: Option<Vec<usize>> = None;
            let __keep_all: bool = __doc_is_unfiltered(&params);
            let (total, __page_ids) = db
                .doc
                .__with_scan(
                    __sel,
                    |r| __keep_all || __doc_scan_matches(r, &params),
                    |__scan: &mut Vec<super::DocScanRef<'_>>| {
                        __doc_scan_sort(__scan, &qp.sort);
                        let __total = __scan.len();
                        let __ids: Vec<_> = qp
                            .pagination
                            .apply(__scan)
                            .iter()
                            .map(|r| r.id)
                            .collect();
                        (__total, __ids)
                    },
                );
            let page: Vec<super::Doc> = __page_ids
                .iter()
                .filter_map(|__id| db.doc.get(*__id))
                .collect();
            (page, total)
        }
    };
    if let Some(__proj) = params.get("projection") {
        return match __proj.as_str() {
            "meta" => {
                let __data: Vec<super::DocMeta> = page
                    .iter()
                    .map(|r| super::DocMeta {
                        id: r.id.clone(),
                        seq: r.seq.clone(),
                        kind: r.kind.clone(),
                    })
                    .collect();
                (
                    StatusCode::OK,
                    Json(__ListEnvelope {
                        data: &__data,
                        total,
                        limit: qp.pagination.limit,
                        offset: qp.pagination.offset,
                    }),
                )
                    .into_response()
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    (
        StatusCode::OK,
        Json(__ListEnvelope {
            data: &page,
            total,
            limit: qp.pagination.limit,
            offset: qp.pagination.offset,
        }),
    )
        .into_response()
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Doc",
    params(
        ("id" = String, Path, description = "Doc"),
        (
            "as_of" = Option<usize>,
            Query,
            description = "Row-count watermark for a point-in-time read (#85); non-numeric → 400"
        )
    ),
    responses(
        (status = 200, description = "Get Doc by ID", body = Doc),
        (status = 404, description = "Not found")
    )
)]
async fn get_doc(
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if let Some(__proj) = params.get("projection") {
        let key = match id.parse::<Uuid>() {
            Ok(key) => key,
            Err(_) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                    .into_response();
            }
        };
        let db = db.read().await;
        return match __proj.as_str() {
            "meta" => {
                match db.doc.get_meta(key) {
                    Some(r) => (StatusCode::OK, Json(r)).into_response(),
                    None => {
                        (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                            .into_response()
                    }
                }
            }
            _ => {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error" : "unknown projection" })),
                )
                    .into_response()
            }
        };
    }
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })))
                .into_response();
        }
    };
    let __as_of: Option<usize> = match params.get("as_of") {
        Some(__w) => {
            match __w.parse::<usize>() {
                Ok(__n) => Some(__n),
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!(
                                { "error" : "as_of must be a non-negative integer watermark"
                                }
                            ),
                        ),
                    )
                        .into_response();
                }
            }
        }
        None => None,
    };
    let db = db.read().await;
    let __found = match __as_of {
        Some(__w) => db.doc.get_at(&forgedb_storage::Snapshot::new(__w), key),
        None => db.doc.get(key),
    };
    match __found {
        Some(record) => (StatusCode::OK, Json(record)).into_response(),
        None => {
            (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" })))
                .into_response()
        }
    }
}
#[utoipa::path(
    post,
    path = "",
    tag = "Doc",
    request_body = Doc,
    responses(
        (status = 201, description = "Create new Doc", body = Doc),
        (
            status = 409,
            description = "Integrity conflict (existing id / duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn create_doc(
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let record = match serde_json::from_value::<super::Doc>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.create_doc(record) {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id" : id.to_string() }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "Doc",
    params(("id" = String, Path, description = "Doc")),
    request_body = Doc,
    responses(
        (status = 200, description = "Replace Doc by ID", body = Doc),
        (status = 404, description = "Not found"),
        (
            status = 409,
            description = "Integrity conflict (duplicate unique / dangling foreign key)"
        ),
        (status = 422, description = "Field constraint violation")
    )
)]
async fn update_doc(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
    Json(payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let record = match serde_json::from_value::<super::Doc>(payload) {
        Ok(record) => record,
        Err(_) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error" : "invalid payload" })),
            );
        }
    };
    let mut db = db.write().await;
    match db.update_doc(key, record) {
        Ok(true) => (StatusCode::OK, Json(json!({ "id" : key.to_string() }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Doc",
    params(("id" = String, Path, description = "Doc")),
    responses(
        (status = 204, description = "Delete Doc by ID"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Referenced by children (on_delete=restrict)")
    )
)]
async fn delete_doc(
    Path(id): Path<String>,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let key = match id.parse::<Uuid>() {
        Ok(key) => key,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error" : "invalid id" })));
        }
    };
    let mut db = db.write().await;
    match db.delete_doc(key) {
        Ok(true) => (StatusCode::NO_CONTENT, Json(json!({}))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error" : "not found" }))),
        Err(e) => {
            let status = StatusCode::from_u16(e.status_code())
                .unwrap_or(StatusCode::CONFLICT);
            (status, Json(json!({ "error" : e.to_string() })))
        }
    }
}
fn doc_apply_sort(
    rows: &mut Vec<super::Doc>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "seq" => rows.sort_by(|a, b| a.seq.cmp(&b.seq)),
        "kind" => rows.sort_by(|a, b| a.kind.cmp(&b.kind)),
        "body_a" => rows.sort_by(|a, b| a.body_a.cmp(&b.body_a)),
        "body_b" => rows.sort_by(|a, b| a.body_b.cmp(&b.body_b)),
        "body_c" => rows.sort_by(|a, b| a.body_c.cmp(&b.body_c)),
        "body_d" => rows.sort_by(|a, b| a.body_d.cmp(&b.body_d)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn __doc_list_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "limit",
        "offset",
        "sort",
        "order",
        "as_of",
        "projection",
        "id",
        "seq",
        "kind",
        "body_a",
        "body_b",
        "body_c",
        "body_d",
    ];
    const __SORTABLE: &[&str] = &[
        "id",
        "seq",
        "kind",
        "body_a",
        "body_b",
        "body_c",
        "body_d",
    ];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if !__unknown.is_empty() {
        __unknown.sort_unstable();
        return Some(
            format!(
                "unknown query parameter `{}`; accepted parameters: {}", __unknown
                .join("`, `"), __ACCEPTED.join(", ")
            ),
        );
    }
    if let Some(__sort) = params.get("sort") {
        if __sort.contains(',') {
            return Some(
                format!(
                    "sort takes one field, got `{}`; sortable fields: {}", __sort,
                    __SORTABLE.join(", ")
                ),
            );
        }
        if !__SORTABLE.contains(&__sort.as_str()) {
            return Some(
                format!(
                    "unknown sort field `{}`; sortable fields: {}", __sort, __SORTABLE
                    .join(", ")
                ),
            );
        }
    }
    if let Some(__order) = params
        .get("order")
        .filter(|__o| forgedb_query_params::SortOrder::from_str(__o).is_none())
    {
        return Some(format!("unknown order `{}`; expected asc or desc", __order));
    }
    None
}
fn __doc_is_unfiltered(params: &HashMap<String, String>) -> bool {
    if params.contains_key("id") {
        return false;
    }
    if params.contains_key("seq") {
        return false;
    }
    if params.contains_key("kind") {
        return false;
    }
    if params.contains_key("body_a") {
        return false;
    }
    if params.contains_key("body_b") {
        return false;
    }
    if params.contains_key("body_c") {
        return false;
    }
    if params.contains_key("body_d") {
        return false;
    }
    true
}
fn __doc_scan_matches(
    record: &super::DocScanRef<'_>,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("seq") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.seq == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("kind") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.kind == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_a") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_a == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_b") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_b == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_c") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_c == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_d") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_d == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn __doc_scan_sort(
    rows: &mut Vec<super::DocScanRef<'_>>,
    sort: &Option<forgedb_query_params::Sort>,
) {
    let Some(sort) = sort.as_ref() else {
        return;
    };
    match sort.field.as_str() {
        "id" => rows.sort_by(|a, b| a.id.cmp(&b.id)),
        "seq" => rows.sort_by(|a, b| a.seq.cmp(&b.seq)),
        "kind" => rows.sort_by(|a, b| a.kind.cmp(&b.kind)),
        "body_a" => rows.sort_by(|a, b| a.body_a.cmp(&b.body_a)),
        "body_b" => rows.sort_by(|a, b| a.body_b.cmp(&b.body_b)),
        "body_c" => rows.sort_by(|a, b| a.body_c.cmp(&b.body_c)),
        "body_d" => rows.sort_by(|a, b| a.body_d.cmp(&b.body_d)),
        _ => return,
    }
    if sort.is_descending() {
        rows.reverse();
    }
}
fn user_event_matches(record: &super::User, params: &HashMap<String, String>) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("name") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.name == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("email") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.email == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("created_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.created_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn user_record_changed(a: &super::User, b: &super::User) -> bool {
    if a.id != b.id {
        return true;
    }
    if a.name != b.name {
        return true;
    }
    if a.email != b.email {
        return true;
    }
    if a.created_at != b.created_at {
        return true;
    }
    false
}
fn __user_stream_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &["id", "name", "email", "created_at"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if __unknown.is_empty() {
        return None;
    }
    __unknown.sort_unstable();
    Some(
        format!(
            "unknown query parameter `{}`; accepted parameters: {}", __unknown
            .join("`, `"), __ACCEPTED.join(", ")
        ),
    )
}
async fn subscribe_user(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __user_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_user_subscription(socket, db, params))
}
async fn handle_user_subscription(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let mut rx = { db.read().await.changefeed.subscribe() };
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "User" {
                    continue;
                }
                let record = { db.read().await.user.read_at(event.row_index) };
                let Some(record) = record else {
                    continue;
                };
                if !user_event_matches(&record, &params) {
                    continue;
                }
                let text = match event.kind {
                    forgedb_changefeed::ChangeKind::Inserted => {
                        serde_json::to_string(
                            &super::UserInserted {
                                user: record,
                            },
                        )
                    }
                    forgedb_changefeed::ChangeKind::Updated => {
                        serde_json::to_string(&super::UserUpdated { user: record })
                    }
                    forgedb_changefeed::ChangeKind::Deleted => {
                        serde_json::to_string(&super::UserDeleted { user: record })
                    }
                    forgedb_changefeed::ChangeKind::Linked => continue,
                };
                let Ok(text) = text else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
fn post_event_matches(record: &super::Post, params: &HashMap<String, String>) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("title") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.title == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("views") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.views == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("published") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.published == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("created_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.created_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn post_record_changed(a: &super::Post, b: &super::Post) -> bool {
    if a.id != b.id {
        return true;
    }
    if a.title != b.title {
        return true;
    }
    if a.views != b.views {
        return true;
    }
    if a.published != b.published {
        return true;
    }
    if a.author != b.author {
        return true;
    }
    if a.created_at != b.created_at {
        return true;
    }
    false
}
fn __post_stream_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &["id", "title", "views", "published", "created_at"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if __unknown.is_empty() {
        return None;
    }
    __unknown.sort_unstable();
    Some(
        format!(
            "unknown query parameter `{}`; accepted parameters: {}", __unknown
            .join("`, `"), __ACCEPTED.join(", ")
        ),
    )
}
async fn subscribe_post(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __post_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_post_subscription(socket, db, params))
}
async fn handle_post_subscription(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let mut rx = { db.read().await.changefeed.subscribe() };
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Post" {
                    continue;
                }
                let record = { db.read().await.post.read_at(event.row_index) };
                let Some(record) = record else {
                    continue;
                };
                if !post_event_matches(&record, &params) {
                    continue;
                }
                let text = match event.kind {
                    forgedb_changefeed::ChangeKind::Inserted => {
                        serde_json::to_string(
                            &super::PostInserted {
                                post: record,
                            },
                        )
                    }
                    forgedb_changefeed::ChangeKind::Updated => {
                        serde_json::to_string(&super::PostUpdated { post: record })
                    }
                    forgedb_changefeed::ChangeKind::Deleted => {
                        serde_json::to_string(&super::PostDeleted { post: record })
                    }
                    forgedb_changefeed::ChangeKind::Linked => continue,
                };
                let Ok(text) = text else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
fn tag_event_matches(record: &super::Tag, params: &HashMap<String, String>) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("name") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.name == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn tag_record_changed(a: &super::Tag, b: &super::Tag) -> bool {
    if a.id != b.id {
        return true;
    }
    if a.name != b.name {
        return true;
    }
    false
}
fn __tag_stream_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &["id", "name"];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if __unknown.is_empty() {
        return None;
    }
    __unknown.sort_unstable();
    Some(
        format!(
            "unknown query parameter `{}`; accepted parameters: {}", __unknown
            .join("`, `"), __ACCEPTED.join(", ")
        ),
    )
}
async fn subscribe_tag(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __tag_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_tag_subscription(socket, db, params))
}
async fn handle_tag_subscription(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let mut rx = { db.read().await.changefeed.subscribe() };
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Tag" {
                    continue;
                }
                let record = { db.read().await.tag.read_at(event.row_index) };
                let Some(record) = record else {
                    continue;
                };
                if !tag_event_matches(&record, &params) {
                    continue;
                }
                let text = match event.kind {
                    forgedb_changefeed::ChangeKind::Inserted => {
                        serde_json::to_string(&super::TagInserted { tag: record })
                    }
                    forgedb_changefeed::ChangeKind::Updated => {
                        serde_json::to_string(&super::TagUpdated { tag: record })
                    }
                    forgedb_changefeed::ChangeKind::Deleted => {
                        serde_json::to_string(&super::TagDeleted { tag: record })
                    }
                    forgedb_changefeed::ChangeKind::Linked => continue,
                };
                let Ok(text) = text else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
fn metric_event_matches(
    record: &super::Metric,
    params: &HashMap<String, String>,
) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("recorded_at") {
        let __ok = match want
            .parse::<forgedb_types::Timestamp>()
            .ok()
            .map(|__ts| __ts.floor_to_micros(1000i64))
        {
            Some(__w) => record.recorded_at == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("device_id") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.device_id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("sample_seq") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.sample_seq == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("region") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.region == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("cpu_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.cpu_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("mem_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.mem_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("disk_pct") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.disk_pct == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("net_rx_bytes") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.net_rx_bytes == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("net_tx_bytes") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.net_tx_bytes == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("req_count") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.req_count == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("err_count") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.err_count == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p50_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p50_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p95_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p95_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("p99_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.p99_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("queue_depth") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.queue_depth == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("open_conns") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.open_conns == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("gc_pause_micros") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.gc_pause_micros == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("uptime_secs") {
        let __ok = match want.parse::<i64>().ok() {
            Some(__w) => record.uptime_secs == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("temp_celsius") {
        let __ok = match want.parse::<f64>().ok() {
            Some(__w) => record.temp_celsius == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("throttled") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.throttled == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("healthy") {
        let __ok = match want.parse::<bool>().ok() {
            Some(__w) => record.healthy == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn metric_record_changed(a: &super::Metric, b: &super::Metric) -> bool {
    if a.id != b.id {
        return true;
    }
    if a.recorded_at != b.recorded_at {
        return true;
    }
    if a.device_id != b.device_id {
        return true;
    }
    if a.sample_seq != b.sample_seq {
        return true;
    }
    if a.region != b.region {
        return true;
    }
    if a.cpu_pct.to_bits() != b.cpu_pct.to_bits() {
        return true;
    }
    if a.mem_pct.to_bits() != b.mem_pct.to_bits() {
        return true;
    }
    if a.disk_pct.to_bits() != b.disk_pct.to_bits() {
        return true;
    }
    if a.net_rx_bytes != b.net_rx_bytes {
        return true;
    }
    if a.net_tx_bytes != b.net_tx_bytes {
        return true;
    }
    if a.req_count != b.req_count {
        return true;
    }
    if a.err_count != b.err_count {
        return true;
    }
    if a.p50_micros != b.p50_micros {
        return true;
    }
    if a.p95_micros != b.p95_micros {
        return true;
    }
    if a.p99_micros != b.p99_micros {
        return true;
    }
    if a.queue_depth != b.queue_depth {
        return true;
    }
    if a.open_conns != b.open_conns {
        return true;
    }
    if a.gc_pause_micros != b.gc_pause_micros {
        return true;
    }
    if a.uptime_secs != b.uptime_secs {
        return true;
    }
    if a.temp_celsius.to_bits() != b.temp_celsius.to_bits() {
        return true;
    }
    if a.throttled != b.throttled {
        return true;
    }
    if a.healthy != b.healthy {
        return true;
    }
    false
}
fn __metric_stream_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "id",
        "recorded_at",
        "device_id",
        "sample_seq",
        "region",
        "cpu_pct",
        "mem_pct",
        "disk_pct",
        "net_rx_bytes",
        "net_tx_bytes",
        "req_count",
        "err_count",
        "p50_micros",
        "p95_micros",
        "p99_micros",
        "queue_depth",
        "open_conns",
        "gc_pause_micros",
        "uptime_secs",
        "temp_celsius",
        "throttled",
        "healthy",
    ];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if __unknown.is_empty() {
        return None;
    }
    __unknown.sort_unstable();
    Some(
        format!(
            "unknown query parameter `{}`; accepted parameters: {}", __unknown
            .join("`, `"), __ACCEPTED.join(", ")
        ),
    )
}
async fn subscribe_metric(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __metric_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_metric_subscription(socket, db, params))
}
async fn handle_metric_subscription(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let mut rx = { db.read().await.changefeed.subscribe() };
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Metric" {
                    continue;
                }
                let record = { db.read().await.metric.read_at(event.row_index) };
                let Some(record) = record else {
                    continue;
                };
                if !metric_event_matches(&record, &params) {
                    continue;
                }
                let text = match event.kind {
                    forgedb_changefeed::ChangeKind::Inserted => {
                        serde_json::to_string(
                            &super::MetricInserted {
                                metric: record,
                            },
                        )
                    }
                    forgedb_changefeed::ChangeKind::Updated => {
                        serde_json::to_string(
                            &super::MetricUpdated {
                                metric: record,
                            },
                        )
                    }
                    forgedb_changefeed::ChangeKind::Deleted => {
                        serde_json::to_string(
                            &super::MetricDeleted {
                                metric: record,
                            },
                        )
                    }
                    forgedb_changefeed::ChangeKind::Linked => continue,
                };
                let Ok(text) = text else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
fn doc_event_matches(record: &super::Doc, params: &HashMap<String, String>) -> bool {
    if params.is_empty() {
        return true;
    }
    if let Some(want) = params.get("id") {
        let __ok = match want.parse::<Uuid>().ok() {
            Some(__w) => record.id == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("seq") {
        let __ok = match want.parse::<u64>().ok() {
            Some(__w) => record.seq == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("kind") {
        let __ok = match want.parse::<u32>().ok() {
            Some(__w) => record.kind == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_a") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_a == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_b") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_b == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_c") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_c == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    if let Some(want) = params.get("body_d") {
        let __ok = match Some(want.clone()) {
            Some(__w) => record.body_d == __w,
            None => false,
        };
        if !__ok {
            return false;
        }
    }
    true
}
fn doc_record_changed(a: &super::Doc, b: &super::Doc) -> bool {
    if a.id != b.id {
        return true;
    }
    if a.seq != b.seq {
        return true;
    }
    if a.kind != b.kind {
        return true;
    }
    if a.body_a != b.body_a {
        return true;
    }
    if a.body_b != b.body_b {
        return true;
    }
    if a.body_c != b.body_c {
        return true;
    }
    if a.body_d != b.body_d {
        return true;
    }
    false
}
fn __doc_stream_param_refusal(params: &HashMap<String, String>) -> Option<String> {
    const __ACCEPTED: &[&str] = &[
        "id",
        "seq",
        "kind",
        "body_a",
        "body_b",
        "body_c",
        "body_d",
    ];
    let mut __unknown: Vec<&str> = params
        .keys()
        .map(|__k| __k.as_str())
        .filter(|__k| !__ACCEPTED.contains(__k))
        .collect();
    if __unknown.is_empty() {
        return None;
    }
    __unknown.sort_unstable();
    Some(
        format!(
            "unknown query parameter `{}`; accepted parameters: {}", __unknown
            .join("`, `"), __ACCEPTED.join(", ")
        ),
    )
}
async fn subscribe_doc(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __doc_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_doc_subscription(socket, db, params))
}
async fn handle_doc_subscription(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let mut rx = { db.read().await.changefeed.subscribe() };
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Doc" {
                    continue;
                }
                let record = { db.read().await.doc.read_at(event.row_index) };
                let Some(record) = record else {
                    continue;
                };
                if !doc_event_matches(&record, &params) {
                    continue;
                }
                let text = match event.kind {
                    forgedb_changefeed::ChangeKind::Inserted => {
                        serde_json::to_string(&super::DocInserted { doc: record })
                    }
                    forgedb_changefeed::ChangeKind::Updated => {
                        serde_json::to_string(&super::DocUpdated { doc: record })
                    }
                    forgedb_changefeed::ChangeKind::Deleted => {
                        serde_json::to_string(&super::DocDeleted { doc: record })
                    }
                    forgedb_changefeed::ChangeKind::Linked => continue,
                };
                let Ok(text) = text else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn subscribe_live_user(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __user_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_user_live_query(socket, db, params))
}
async fn handle_user_live_query(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let __keep_all: bool = __user_is_unfiltered(&params);
    let mut rx = { db.read().await.changefeed.subscribe() };
    let mut members: HashMap<Uuid, super::User> = HashMap::new();
    {
        let rows: Vec<super::User> = {
            let g = db.read().await;
            let __ids = g
                .user
                .__with_scan(
                    None,
                    |r| __keep_all || __user_scan_matches(r, &params),
                    |__scan: &mut Vec<super::UserScanRef<'_>>| {
                        __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                    },
                );
            __ids.into_iter().filter_map(|__id| g.user.get(__id)).collect()
        };
        for r in &rows {
            members.insert(r.id, r.clone());
        }
        let init = super::UserLiveDelta::Init { rows };
        if let Ok(text) = serde_json::to_string(&init) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "User" {
                    continue;
                }
                let current: Vec<super::User> = {
                    let g = db.read().await;
                    let __ids = g
                        .user
                        .__with_scan(
                            None,
                            |r| __keep_all || __user_scan_matches(r, &params),
                            |__scan: &mut Vec<super::UserScanRef<'_>>| {
                                __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                            },
                        );
                    __ids.into_iter().filter_map(|__id| g.user.get(__id)).collect()
                };
                let mut next: HashMap<Uuid, super::User> = HashMap::new();
                let mut deltas: Vec<super::UserLiveDelta> = Vec::new();
                for r in current {
                    let id = r.id;
                    match members.get(&id) {
                        None => {
                            deltas
                                .push(super::UserLiveDelta::Added {
                                    row: r.clone(),
                                })
                        }
                        Some(prev) if user_record_changed(prev, &r) => {
                            deltas
                                .push(super::UserLiveDelta::Updated {
                                    row: r.clone(),
                                })
                        }
                        _ => {}
                    }
                    next.insert(id, r);
                }
                for id in members.keys() {
                    if !next.contains_key(id) {
                        deltas
                            .push(super::UserLiveDelta::Removed {
                                id: *id,
                            });
                    }
                }
                members = next;
                for d in deltas {
                    let Ok(text) = serde_json::to_string(&d) else {
                        continue;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn subscribe_live_post(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __post_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_post_live_query(socket, db, params))
}
async fn handle_post_live_query(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let __keep_all: bool = __post_is_unfiltered(&params);
    let mut rx = { db.read().await.changefeed.subscribe() };
    let mut members: HashMap<Uuid, super::Post> = HashMap::new();
    {
        let rows: Vec<super::Post> = {
            let g = db.read().await;
            let __ids = g
                .post
                .__with_scan(
                    None,
                    |r| __keep_all || __post_scan_matches(r, &params),
                    |__scan: &mut Vec<super::PostScanRef<'_>>| {
                        __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                    },
                );
            __ids.into_iter().filter_map(|__id| g.post.get(__id)).collect()
        };
        for r in &rows {
            members.insert(r.id, r.clone());
        }
        let init = super::PostLiveDelta::Init { rows };
        if let Ok(text) = serde_json::to_string(&init) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Post" {
                    continue;
                }
                let current: Vec<super::Post> = {
                    let g = db.read().await;
                    let __ids = g
                        .post
                        .__with_scan(
                            None,
                            |r| __keep_all || __post_scan_matches(r, &params),
                            |__scan: &mut Vec<super::PostScanRef<'_>>| {
                                __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                            },
                        );
                    __ids.into_iter().filter_map(|__id| g.post.get(__id)).collect()
                };
                let mut next: HashMap<Uuid, super::Post> = HashMap::new();
                let mut deltas: Vec<super::PostLiveDelta> = Vec::new();
                for r in current {
                    let id = r.id;
                    match members.get(&id) {
                        None => {
                            deltas
                                .push(super::PostLiveDelta::Added {
                                    row: r.clone(),
                                })
                        }
                        Some(prev) if post_record_changed(prev, &r) => {
                            deltas
                                .push(super::PostLiveDelta::Updated {
                                    row: r.clone(),
                                })
                        }
                        _ => {}
                    }
                    next.insert(id, r);
                }
                for id in members.keys() {
                    if !next.contains_key(id) {
                        deltas
                            .push(super::PostLiveDelta::Removed {
                                id: *id,
                            });
                    }
                }
                members = next;
                for d in deltas {
                    let Ok(text) = serde_json::to_string(&d) else {
                        continue;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn subscribe_live_tag(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __tag_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_tag_live_query(socket, db, params))
}
async fn handle_tag_live_query(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let __keep_all: bool = __tag_is_unfiltered(&params);
    let mut rx = { db.read().await.changefeed.subscribe() };
    let mut members: HashMap<Uuid, super::Tag> = HashMap::new();
    {
        let rows: Vec<super::Tag> = {
            let g = db.read().await;
            let __ids = g
                .tag
                .__with_scan(
                    None,
                    |r| __keep_all || __tag_scan_matches(r, &params),
                    |__scan: &mut Vec<super::TagScanRef<'_>>| {
                        __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                    },
                );
            __ids.into_iter().filter_map(|__id| g.tag.get(__id)).collect()
        };
        for r in &rows {
            members.insert(r.id, r.clone());
        }
        let init = super::TagLiveDelta::Init { rows };
        if let Ok(text) = serde_json::to_string(&init) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Tag" {
                    continue;
                }
                let current: Vec<super::Tag> = {
                    let g = db.read().await;
                    let __ids = g
                        .tag
                        .__with_scan(
                            None,
                            |r| __keep_all || __tag_scan_matches(r, &params),
                            |__scan: &mut Vec<super::TagScanRef<'_>>| {
                                __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                            },
                        );
                    __ids.into_iter().filter_map(|__id| g.tag.get(__id)).collect()
                };
                let mut next: HashMap<Uuid, super::Tag> = HashMap::new();
                let mut deltas: Vec<super::TagLiveDelta> = Vec::new();
                for r in current {
                    let id = r.id;
                    match members.get(&id) {
                        None => {
                            deltas
                                .push(super::TagLiveDelta::Added {
                                    row: r.clone(),
                                })
                        }
                        Some(prev) if tag_record_changed(prev, &r) => {
                            deltas
                                .push(super::TagLiveDelta::Updated {
                                    row: r.clone(),
                                })
                        }
                        _ => {}
                    }
                    next.insert(id, r);
                }
                for id in members.keys() {
                    if !next.contains_key(id) {
                        deltas
                            .push(super::TagLiveDelta::Removed {
                                id: *id,
                            });
                    }
                }
                members = next;
                for d in deltas {
                    let Ok(text) = serde_json::to_string(&d) else {
                        continue;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn subscribe_live_metric(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __metric_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_metric_live_query(socket, db, params))
}
async fn handle_metric_live_query(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let __keep_all: bool = __metric_is_unfiltered(&params);
    let mut rx = { db.read().await.changefeed.subscribe() };
    let mut members: HashMap<Uuid, super::Metric> = HashMap::new();
    {
        let rows: Vec<super::Metric> = {
            let g = db.read().await;
            let __ids = g
                .metric
                .__with_scan(
                    None,
                    |r| __keep_all || __metric_scan_matches(r, &params),
                    |__scan: &mut Vec<super::MetricScanRef<'_>>| {
                        __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                    },
                );
            __ids.into_iter().filter_map(|__id| g.metric.get(__id)).collect()
        };
        for r in &rows {
            members.insert(r.id, r.clone());
        }
        let init = super::MetricLiveDelta::Init {
            rows,
        };
        if let Ok(text) = serde_json::to_string(&init) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Metric" {
                    continue;
                }
                let current: Vec<super::Metric> = {
                    let g = db.read().await;
                    let __ids = g
                        .metric
                        .__with_scan(
                            None,
                            |r| __keep_all || __metric_scan_matches(r, &params),
                            |__scan: &mut Vec<super::MetricScanRef<'_>>| {
                                __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                            },
                        );
                    __ids.into_iter().filter_map(|__id| g.metric.get(__id)).collect()
                };
                let mut next: HashMap<Uuid, super::Metric> = HashMap::new();
                let mut deltas: Vec<super::MetricLiveDelta> = Vec::new();
                for r in current {
                    let id = r.id;
                    match members.get(&id) {
                        None => {
                            deltas
                                .push(super::MetricLiveDelta::Added {
                                    row: r.clone(),
                                })
                        }
                        Some(prev) if metric_record_changed(prev, &r) => {
                            deltas
                                .push(super::MetricLiveDelta::Updated {
                                    row: r.clone(),
                                })
                        }
                        _ => {}
                    }
                    next.insert(id, r);
                }
                for id in members.keys() {
                    if !next.contains_key(id) {
                        deltas
                            .push(super::MetricLiveDelta::Removed {
                                id: *id,
                            });
                    }
                }
                members = next;
                for d in deltas {
                    let Ok(text) = serde_json::to_string(&d) else {
                        continue;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn subscribe_live_doc(
    Query(params): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    axum::Extension(allowed): axum::Extension<AllowedOrigins>,
    ws: WebSocketUpgrade,
    State(db): State<Arc<RwLock<super::Database>>>,
) -> Response {
    if !allowed.permits(__origin_of(&headers)) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    if let Some(__refusal) = __doc_stream_param_refusal(&params) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error" : __refusal })))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_doc_live_query(socket, db, params))
}
async fn handle_doc_live_query(
    mut socket: WebSocket,
    db: Arc<RwLock<super::Database>>,
    params: HashMap<String, String>,
) {
    let __keep_all: bool = __doc_is_unfiltered(&params);
    let mut rx = { db.read().await.changefeed.subscribe() };
    let mut members: HashMap<Uuid, super::Doc> = HashMap::new();
    {
        let rows: Vec<super::Doc> = {
            let g = db.read().await;
            let __ids = g
                .doc
                .__with_scan(
                    None,
                    |r| __keep_all || __doc_scan_matches(r, &params),
                    |__scan: &mut Vec<super::DocScanRef<'_>>| {
                        __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                    },
                );
            __ids.into_iter().filter_map(|__id| g.doc.get(__id)).collect()
        };
        for r in &rows {
            members.insert(r.id, r.clone());
        }
        let init = super::DocLiveDelta::Init { rows };
        if let Ok(text) = serde_json::to_string(&init) {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
    loop {
        match rx.recv().await {
            Ok(event) => {
                if event.model != "Doc" {
                    continue;
                }
                let current: Vec<super::Doc> = {
                    let g = db.read().await;
                    let __ids = g
                        .doc
                        .__with_scan(
                            None,
                            |r| __keep_all || __doc_scan_matches(r, &params),
                            |__scan: &mut Vec<super::DocScanRef<'_>>| {
                                __scan.iter().map(|r| r.id).collect::<Vec<_>>()
                            },
                        );
                    __ids.into_iter().filter_map(|__id| g.doc.get(__id)).collect()
                };
                let mut next: HashMap<Uuid, super::Doc> = HashMap::new();
                let mut deltas: Vec<super::DocLiveDelta> = Vec::new();
                for r in current {
                    let id = r.id;
                    match members.get(&id) {
                        None => {
                            deltas
                                .push(super::DocLiveDelta::Added {
                                    row: r.clone(),
                                })
                        }
                        Some(prev) if doc_record_changed(prev, &r) => {
                            deltas
                                .push(super::DocLiveDelta::Updated {
                                    row: r.clone(),
                                })
                        }
                        _ => {}
                    }
                    next.insert(id, r);
                }
                for id in members.keys() {
                    if !next.contains_key(id) {
                        deltas
                            .push(super::DocLiveDelta::Removed {
                                id: *id,
                            });
                    }
                }
                members = next;
                for d in deltas {
                    let Ok(text) = serde_json::to_string(&d) else {
                        continue;
                    };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}
async fn __health() -> (StatusCode, Json<serde_json::Value>) {
    (StatusCode::OK, Json(json!({ "status" : "ok" })))
}
async fn __ready(
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let _guard = db.read().await;
    (StatusCode::OK, Json(json!({ "status" : "ready" })))
}
async fn __metrics(
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let db = db.read().await;
    let per_model = json!(
        { "User" : db.user.live_count(), "Post" : db.post.live_count(), "Tag" : db.tag
        .live_count(), "Metric" : db.metric.live_count(), "Doc" : db.doc.live_count(), }
    );
    let total_rows: usize = 0 + db.user.live_count() + db.post.live_count()
        + db.tag.live_count() + db.metric.live_count() + db.doc.live_count();
    let body = json!(
        { "model_count" : 5usize, "total_rows" : total_rows, "rows_per_model" :
        per_model, }
    );
    (StatusCode::OK, Json(body))
}
async fn __snapshot(
    State(db): State<Arc<RwLock<super::Database>>>,
) -> (StatusCode, Json<serde_json::Value>) {
    let db = db.read().await;
    let watermarks = json!(
        { "User" : db.user.row_count(), "Post" : db.post.row_count(), "Tag" : db.tag
        .row_count(), "Metric" : db.metric.row_count(), "Doc" : db.doc.row_count(), }
    );
    (StatusCode::OK, Json(json!({ "watermarks" : watermarks })))
}
#[derive(OpenApi)]
#[openapi(
    paths(
        list_user,
        list_post,
        list_tag,
        list_metric,
        list_doc,
        get_user,
        get_post,
        get_tag,
        get_metric,
        get_doc,
        create_user,
        create_post,
        create_tag,
        create_metric,
        create_doc,
        update_user,
        update_post,
        update_tag,
        update_metric,
        update_doc,
        delete_user,
        delete_post,
        delete_tag,
        delete_metric,
        delete_doc,
    ),
    components(schemas(User, Post, Tag, Metric, Doc)),
    tags(
        (
            name = stringify!(User),
            description = concat!(stringify!(User), " operations")
        ),
        (
            name = stringify!(Post),
            description = concat!(stringify!(Post), " operations")
        ),
        (name = stringify!(Tag), description = concat!(stringify!(Tag), " operations")),
        (
            name = stringify!(Metric),
            description = concat!(stringify!(Metric), " operations")
        ),
        (name = stringify!(Doc), description = concat!(stringify!(Doc), " operations"))
    )
)]
pub struct ApiDoc;
pub fn openapi_json() -> String {
    ApiDoc::openapi().to_json().unwrap()
}
fn __data_routes() -> Router<Arc<RwLock<super::Database>>> {
    Router::new()
        .route(concat!("/api/", "user"), get(list_user))
        .route(concat!("/api/", "user"), post(create_user))
        .route(
            concat!("/api/", "user", "/{id}"),
            get(get_user).put(update_user).delete(delete_user),
        )
        .route(concat!("/subscribe/", "user"), get(subscribe_user))
        .route(concat!("/live-query/", "user"), get(subscribe_live_user))
        .route(concat!("/api/", "post"), get(list_post))
        .route(concat!("/api/", "post"), post(create_post))
        .route(
            concat!("/api/", "post", "/{id}"),
            get(get_post).put(update_post).delete(delete_post),
        )
        .route(concat!("/subscribe/", "post"), get(subscribe_post))
        .route(concat!("/live-query/", "post"), get(subscribe_live_post))
        .route(concat!("/api/", "tag"), get(list_tag))
        .route(concat!("/api/", "tag"), post(create_tag))
        .route(
            concat!("/api/", "tag", "/{id}"),
            get(get_tag).put(update_tag).delete(delete_tag),
        )
        .route(concat!("/subscribe/", "tag"), get(subscribe_tag))
        .route(concat!("/live-query/", "tag"), get(subscribe_live_tag))
        .route(concat!("/api/", "metric"), get(list_metric))
        .route(concat!("/api/", "metric"), post(create_metric))
        .route(
            concat!("/api/", "metric", "/{id}"),
            get(get_metric).put(update_metric).delete(delete_metric),
        )
        .route(concat!("/subscribe/", "metric"), get(subscribe_metric))
        .route(concat!("/live-query/", "metric"), get(subscribe_live_metric))
        .route(concat!("/api/", "doc"), get(list_doc))
        .route(concat!("/api/", "doc"), post(create_doc))
        .route(
            concat!("/api/", "doc", "/{id}"),
            get(get_doc).put(update_doc).delete(delete_doc),
        )
        .route(concat!("/subscribe/", "doc"), get(subscribe_doc))
        .route(concat!("/live-query/", "doc"), get(subscribe_live_doc))
}
fn __ops_routes() -> Router<Arc<RwLock<super::Database>>> {
    Router::new()
        .route("/health", get(__health))
        .route("/ready", get(__ready))
        .route("/metrics", get(__metrics))
        .route("/snapshot", get(__snapshot))
}
pub fn create_router(db: Arc<RwLock<super::Database>>) -> Router {
    create_router_with_options(db, HttpOptions::default())
}
#[derive(Debug, Clone, Default)]
pub struct HttpOptions {
    pub allowed_origins: Option<Vec<String>>,
}
pub fn parse_origins(raw: &str) -> Result<Option<Vec<String>>, String> {
    let parts: Vec<String> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let wildcards = parts.iter().filter(|p| p.as_str() == "*").count();
    if wildcards > 0 && parts.len() > 1 {
        return Err(
            "`*` cannot be combined with explicit origins — use either a \
                         single `*` or an explicit list"
                .to_string(),
        );
    }
    for p in &parts {
        if axum::http::HeaderValue::from_str(p).is_err() {
            return Err(format!("`{p}` is not a valid origin header value"));
        }
    }
    Ok(Some(parts))
}
#[derive(Debug, Clone)]
pub struct AllowedOrigins(pub Option<Arc<Vec<String>>>);
impl AllowedOrigins {
    pub fn permits(&self, origin: Option<&str>) -> bool {
        match (&self.0, origin) {
            (None, _) => true,
            (Some(_), None) => true,
            (Some(list), Some(o)) => list.iter().any(|a| a == "*" || a == o),
        }
    }
}
fn __origin_of(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok())
}
fn __cors_layer(
    origins: &Option<Arc<Vec<String>>>,
) -> Option<tower_http::cors::CorsLayer> {
    let list = origins.as_ref()?;
    let methods = [
        axum::http::Method::GET,
        axum::http::Method::POST,
        axum::http::Method::PUT,
        axum::http::Method::DELETE,
    ];
    let headers = [axum::http::header::CONTENT_TYPE, axum::http::header::AUTHORIZATION];
    let layer = tower_http::cors::CorsLayer::new()
        .allow_methods(methods)
        .allow_headers(headers);
    if list.iter().any(|o| o == "*") {
        return Some(layer.allow_origin(tower_http::cors::Any));
    }
    let parsed: Vec<axum::http::HeaderValue> = list
        .iter()
        .filter_map(|o| axum::http::HeaderValue::from_str(o).ok())
        .collect();
    Some(layer.allow_origin(parsed))
}
fn __apply_origin_layers(
    router: Router<Arc<RwLock<super::Database>>>,
    opts: HttpOptions,
) -> Router<Arc<RwLock<super::Database>>> {
    let origins = opts.allowed_origins.map(Arc::new);
    let cors = __cors_layer(&origins);
    let router = router.layer(axum::Extension(AllowedOrigins(origins)));
    match cors {
        Some(layer) => router.layer(layer),
        None => router,
    }
}
pub fn create_router_with_options(
    db: Arc<RwLock<super::Database>>,
    opts: HttpOptions,
) -> Router {
    let router = __data_routes()
        .merge(__ops_routes())
        .layer(tower_http::trace::TraceLayer::new_for_http());
    __apply_origin_layers(router, opts).with_state(db)
}
pub fn create_router_with_auth(
    db: Arc<RwLock<super::Database>>,
    auth: Arc<forgedb_auth::Authenticator>,
) -> Router {
    create_router_with_auth_and_options(db, auth, HttpOptions::default())
}
pub fn create_router_with_auth_and_options(
    db: Arc<RwLock<super::Database>>,
    auth: Arc<forgedb_auth::Authenticator>,
    opts: HttpOptions,
) -> Router {
    let guarded = __data_routes()
        .layer(
            axum::middleware::from_fn_with_state(
                auth,
                forgedb_auth::axum_mw::require_tenant,
            ),
        );
    let router = guarded
        .merge(__ops_routes())
        .layer(tower_http::trace::TraceLayer::new_for_http());
    __apply_origin_layers(router, opts).with_state(db)
}
