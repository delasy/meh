pub mod access;
pub mod account;
pub mod api;
pub mod commands;
pub mod devices;
pub mod error;
pub mod flags;
pub mod github;
pub mod legacy_chats;
pub mod partial_file;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a request from an agent uses the rest")
)]
pub mod permissions;
pub mod repositories;
pub mod servers;
pub mod settings;
pub mod sign_ins;
pub mod signing_in;
pub mod skills_found;
pub mod space_clients;
pub mod stream_guard;
pub mod streams;
pub mod thread_order;
pub mod threads;
pub mod update_event;
