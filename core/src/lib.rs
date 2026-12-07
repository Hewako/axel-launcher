//! Ядро лаунчера Axel': библиотека без зависимости от интерфейса.
//! Интерфейс (Tauri) и CLI — тонкие обёртки над этими модулями.

#[cfg(all(feature = "dev-launch", not(debug_assertions)))]
compile_error!(
    "dev-launch (запуск без входа) разрешён только в отладочной сборке и не должен попадать в релиз"
);

pub mod account;
pub mod ai;
pub mod archive;
pub mod assistant;
pub mod catalog;
pub mod compare;
pub mod configs;
pub mod cover;
pub mod curseforge;
pub mod diagnostics;
pub mod download;
pub mod error;
pub mod filestore;
pub mod friends;
pub mod hardware;
pub mod history;
pub mod import;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod launchers;
pub mod loader;
pub mod logmask;
pub mod map;
pub mod metadata;
pub mod metered;
pub mod mods;
pub mod nbt;
pub mod net;
pub mod news;
pub mod notes;
pub mod optifine;
pub mod options;
pub mod paths;
pub mod relocate;
pub mod resources;
pub mod room;
pub mod russify;
pub mod servers;
pub mod settings;
pub mod share;
pub mod shared_options;
pub mod skin;
pub mod snapshot;
pub mod themes;
pub mod translator;
pub mod trash;
pub mod updates;
pub mod worlds;
pub mod worldshare;

pub use error::{Error, Result};
pub use net::USER_AGENT;
