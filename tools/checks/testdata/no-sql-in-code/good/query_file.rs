async fn f(pool: &sqlx::PgPool) {
    let _ = sqlx::query_file!("queries/get_run.sql", 1).fetch_one(pool).await;
    let _ = sqlx::query_file_as!(Row, "queries/list.sql").fetch_all(pool).await;
    let _ = sqlx::query_file_scalar!("queries/count.sql").fetch_one(pool).await;
}
