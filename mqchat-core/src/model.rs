use serde::{Deserialize, Serialize};
use ulid::Ulid;
use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

impl User {
    pub fn new(name: String) -> Self {
        Self {
            id: Ulid::new().to_string(),
            name,
            created_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub created_by: String, // User ID
    pub created_at: DateTime<Utc>,
}

impl Room {
    pub fn new(name: String, created_by: String) -> Self {
        Self {
            id: format!("room.{}", Ulid::new().to_string()), // Custom ID format for topic
            name,
            created_by,
            created_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub room_id: String,
    pub sender_id: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

impl Message {
    pub fn new(room_id: String, sender_id: String, body: String) -> Self {
        Self {
            id: Ulid::new().to_string(),
            room_id,
            sender_id,
            body,
            created_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum DeliveryState {
    Pending,
    InFlight,
    Acked,
    Retrying,
    Dlq,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Delivery {
    pub id: String,
    pub message_id: String,
    pub room_id: String,
    pub to_user_id: String,
    pub queue_name: String, // e.g., "inbox.<user_id>"
    pub state: DeliveryState,
    pub attempts: u32,
    pub available_at: DateTime<Utc>,
    pub deadline_at: DateTime<Utc>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Delivery {
    pub fn new(message_id: String, room_id: String, to_user_id: String, deadline_duration: chrono::Duration) -> Self {
        let now = Utc::now();
        Self {
            id: Ulid::new().to_string(),
            message_id,
            room_id,
            to_user_id: to_user_id.clone(),
            queue_name: format!("inbox.{}", to_user_id),
            state: DeliveryState::Pending,
            attempts: 0,
            available_at: now,
            deadline_at: now + deadline_duration,
            last_error: None,
            created_at: now,
            updated_at: now,
        }
    }
}
