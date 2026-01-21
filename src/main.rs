mod api;
mod database;
mod models;
// Remove benchmarks module from main binary
// mod benchmarks;

use crate::api::{AppState, create_router};
use crate::database::Database;
use tracing_subscriber;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize tracing
    tracing_subscriber::fmt::init();

    // Create and initialize database
    let database = Database::new();

    // Generate sample data for testing
    tracing::info!("Generating sample data...");
    database.generate_sample_data(10_000).map_err(|e| {
        tracing::error!("Failed to generate sample data: {}", e);
        e
    })?;

    tracing::info!("Loaded {} products into memory", database.total_products());

    // Create application state
    let state = AppState::new(database);

    // Create router
    let app = create_router(state);

    // Run server
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .map_err(|e| {
            tracing::error!("Failed to bind to address: {}", e);
            e
        })?;

    tracing::info!("Server listening on {}", listener.local_addr().unwrap());
    tracing::info!("API endpoints available:");
    tracing::info!("  GET / - Root endpoint");
    tracing::info!("  GET /health - Health check");
    tracing::info!("  GET /products - Get products with filtering");
    tracing::info!("  GET /products/{{id}} - Get product by ID");
    tracing::info!("  GET /benchmark/json - Benchmark JSON serialization");
    tracing::info!("  GET /benchmark/rkyv - Benchmark rkyv serialization");
    tracing::info!("  POST /database/import/json - Import products from JSON file");
    tracing::info!("  POST /database/export/rkyv - Export database to rkyv file");
    tracing::info!("  POST /database/import/rkyv - Import database from rkyv file");
    tracing::info!("  POST /database/export/json - Export products to JSON file");

    axum::serve(listener, app).await.map_err(|e| {
        tracing::error!("Server error: {}", e);
        e
    })?;

    Ok(())
}
