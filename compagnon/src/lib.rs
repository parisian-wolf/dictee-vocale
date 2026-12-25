//! Compagnon du mod « mains libres » : micro + détecteur + boutons de Claude Desktop.
pub mod boutons;
pub mod detecteur;
pub mod service;
pub mod son;
#[cfg(windows)]
pub mod windows_os;
