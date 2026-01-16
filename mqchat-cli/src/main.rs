use clap::{Parser, Subcommand};
use reqwest::Client;
use serde_json::json;
use anyhow::Result;

#[derive(Parser)]
#[command(name = "mqchat")]
#[command(about = "CLI for MQ Chat Lab", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    #[arg(long, default_value = "http://localhost:3000/api/v1")]
    url: String,
}

#[derive(Subcommand)]
enum Commands {
    /// User management
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
    /// Room management
    Room {
        #[command(subcommand)]
        cmd: RoomCmd,
    },
    /// Send a message
    Send {
        #[arg(long)]
        room: String,
        #[arg(long)]
        from: String,
        message: String,
    },
    /// Pull inbox
    Inbox {
        #[command(subcommand)]
        cmd: InboxCmd,
    },
    /// Ack a delivery
    Ack {
        id: String,
        #[arg(long)]
        user: String,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    Add { name: String },
    List,
}

#[derive(Subcommand)]
enum RoomCmd {
    Create {
        name: String,
        #[arg(long)]
        by: String,
    },
    Join {
        room: String,
        user: String,
    },
}

#[derive(Subcommand)]
enum InboxCmd {
    Pull {
        user: String,
        #[arg(long, default_value = "10")]
        max: usize,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let client = Client::new();
    let base = cli.url;

    match cli.command {
        Commands::User { cmd } => match cmd {
            UserCmd::Add { name } => {
                let res = client.post(format!("{}/users", base))
                    .json(&json!({ "name": name }))
                    .send().await?
                    .json::<serde_json::Value>().await?;
                println!("{}", serde_json::to_string_pretty(&res)?);
            }
            UserCmd::List => {
                let res = client.get(format!("{}/users", base)).send().await?.json::<serde_json::Value>().await?;
                println!("{}", serde_json::to_string_pretty(&res)?);
            }
        },
        Commands::Room { cmd } => match cmd {
            RoomCmd::Create { name, by } => {
                let res = client.post(format!("{}/rooms", base))
                    .json(&json!({ "name": name, "created_by": by }))
                    .send().await?
                    .json::<serde_json::Value>().await?;
                println!("{}", serde_json::to_string_pretty(&res)?);
            }
            RoomCmd::Join { room, user } => {
                let status = client.post(format!("{}/rooms/{}/join", base, room))
                    .json(&json!({ "user_id": user }))
                    .send().await?
                    .status();
                if status.is_success() {
                    println!("Joined room {}", room);
                } else {
                    println!("Failed to join");
                }
            }
        },
        Commands::Send { room, from, message } => {
            let res = client.post(format!("{}/rooms/{}/messages", base, room))
                .json(&json!({ "sender_id": from, "body": message }))
                .send().await?
                .json::<serde_json::Value>().await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        },
        Commands::Inbox { cmd } => match cmd {
            InboxCmd::Pull { user, max } => {
                 let res = client.post(format!("{}/inbox/{}/pull", base, user))
                     .json(&json!({ "max": max }))
                     .send().await?
                     .json::<serde_json::Value>().await?;
                 println!("{}", serde_json::to_string_pretty(&res)?);
            }
        },
        Commands::Ack { id, user } => {
            let status = client.post(format!("{}/deliveries/{}/ack", base, id))
                .json(&json!({ "user_id": user }))
                .send().await?
                .status();
            if status.is_success() {
                println!("Acked delivery {}", id);
            } else {
                 println!("Failed to ack");
            }
        }
    }

    Ok(())
}
