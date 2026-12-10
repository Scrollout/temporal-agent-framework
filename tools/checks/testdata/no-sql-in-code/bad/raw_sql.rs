async fn f(pool: &sqlx::PgPool) {
    sqlx::raw_sql(Q).execute(pool).await.unwrap();
}
