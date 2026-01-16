use axum::{
    extract::{Path, State, Json},
    routing::{get, post},
    Router,
    http::StatusCode,
    response::IntoResponse,
};
use mqchat_core::{Broker, User, Delivery};
use std::sync::{Arc, RwLock};
use tower_http::{cors::CorsLayer, trace::TraceLayer, services::ServeDir};
use tokio::time::{self, Duration};
use serde::{Deserialize, Serialize};
use tracing::{info};

// State Sharing
type SharedState = Arc<RwLock<Broker>>;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    
    let broker = Broker::new();
    let state = Arc::new(RwLock::new(broker));
    
    // Background Task for Timeouts
    let bg_state = state.clone();
    tokio::spawn(async move {
        let mut interval = time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            {
                // Scope the lock
                if let Ok(mut b) = bg_state.write() {
                    let changed = b.tick_timeouts();
                    if !changed.is_empty() {
                         info!("Timeouts processed for: {:?}", changed);
                    }
                }
            }
        }
    });

    // Router
    let app = Router::new()
        .route("/api/v1/users", post(create_user).get(list_users))
        .route("/api/v1/rooms", post(create_room))
        .route("/api/v1/rooms/:id/join", post(join_room))
        .route("/api/v1/rooms/:id/messages", post(publish_message))
        //.route("/api/v1/rooms/:id/messages", get(get_room_messages)) // Optional: Chat history (not in core spec but useful)
        .route("/api/v1/inbox/:id/pull", post(pull_inbox))
        .route("/api/v1/deliveries/:id/ack", post(ack_delivery))
        .route("/api/v1/dlq/:user_id/requeue", post(requeue_dlq))
        .route("/api/v1/debug/state", get(debug_state))
        .nest_service("/", ServeDir::new("web"))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    info!("listening on {}", listener.local_addr().unwrap());
    axum::serve(listener, app).await.unwrap();
}

// DTOs
#[derive(Deserialize)]
struct CreateUserReq {
    name: String,
}

#[derive(Deserialize)]
struct CreateRoomReq {
    name: String,
    created_by: String,
}

#[derive(Deserialize)]
struct JoinRoomReq {
    user_id: String,
}

#[derive(Deserialize)]
struct PublishMessageReq {
    sender_id: String,
    body: String,
}

#[derive(Deserialize)]
struct PullInboxReq {
    max: usize,
}

#[derive(Deserialize)]
struct AckReq {
    user_id: String,
}

// Handlers

async fn create_user(
    State(state): State<SharedState>,
    Json(payload): Json<CreateUserReq>,
) ->  impl IntoResponse {
    let mut broker = state.write().unwrap();
    let user = broker.create_user(payload.name);
    (StatusCode::CREATED, Json(user))
}

async fn list_users(
    State(state): State<SharedState>,
) -> impl IntoResponse {
    let broker = state.read().unwrap();
    let users: Vec<User> = broker.users.values().cloned().collect();
    Json(users)
}

async fn create_room(
    State(state): State<SharedState>,
    Json(payload): Json<CreateRoomReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.create_room(payload.name, payload.created_by) {
        Ok(room) => (StatusCode::CREATED, Json(room)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn join_room(
    State(state): State<SharedState>,
    Path(room_id): Path<String>,
    Json(payload): Json<JoinRoomReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.join_room(room_id, payload.user_id) {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn publish_message(
    State(state): State<SharedState>,
    Path(room_id): Path<String>,
    Json(payload): Json<PublishMessageReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.publish_message(room_id, payload.sender_id, payload.body) {
        Ok((msg, _deliveries)) => (StatusCode::CREATED, Json(msg)).into_response(), // Returning msg, ignoring deliveries details for response for now
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Serialize)]
struct DeliveryResponse {
    #[serde(flatten)]
    delivery: Delivery,
    message_body: String,
    sender_id: String,
}

async fn pull_inbox(
    State(state): State<SharedState>,
    Path(user_id): Path<String>,
    Json(payload): Json<PullInboxReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.pull_deliveries(user_id, payload.max) {
        Ok(deliveries) => {
             let response: Vec<DeliveryResponse> = deliveries.into_iter().map(|d| {
                let msg = broker.messages.get(&d.message_id);
                DeliveryResponse {
                    delivery: d,
                    message_body: msg.map(|m| m.body.clone()).unwrap_or_else(|| "MISSING".to_string()),
                    sender_id: msg.map(|m| m.sender_id.clone()).unwrap_or_else(|| "UNKNOWN".to_string()),
                }
            }).collect();
            Json(response).into_response()
        },
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn ack_delivery(
    State(state): State<SharedState>,
    Path(delivery_id): Path<String>,
    Json(payload): Json<AckReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.ack_delivery(delivery_id, payload.user_id) {
         Ok(_) => StatusCode::OK.into_response(),
         Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct RequeueReq {
    delivery_id: String,
}

async fn requeue_dlq(
    State(state): State<SharedState>,
    Path(user_id): Path<String>,
    Json(payload): Json<RequeueReq>,
) -> impl IntoResponse {
    let mut broker = state.write().unwrap();
    match broker.requeue_dlq(user_id, payload.delivery_id) {
         Ok(_) => StatusCode::OK.into_response(),
         Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Serialize)]
struct DebugState {
    users: Vec<User>,
    rooms: Vec<mqchat_core::Room>,
    deliveries_count: usize,
    messages_count: usize,
    queue_sizes: std::collections::HashMap<String, usize>,
}

async fn debug_state(
    State(state): State<SharedState>,
) -> impl IntoResponse {
    let broker = state.read().unwrap();
    let queue_sizes = broker.user_queues.iter().map(|(k, v)| (k.clone(), v.len())).collect();
    
    let debug = DebugState {
        users: broker.users.values().cloned().collect(),
        rooms: broker.rooms.values().cloned().collect(),
        deliveries_count: broker.deliveries.len(),
        messages_count: broker.messages.len(),
        queue_sizes,
    };
    Json(debug)
}
