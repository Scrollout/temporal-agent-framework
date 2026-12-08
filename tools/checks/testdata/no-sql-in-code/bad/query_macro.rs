async fn f(pool: &sqlx::PgPool) {
    let _ = sqlx::query!("x").fetch_one(pool).await;
}
