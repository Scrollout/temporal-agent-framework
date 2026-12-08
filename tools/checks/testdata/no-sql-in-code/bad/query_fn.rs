async fn f(pool: &sqlx::PgPool) {
    let _ = sqlx::query_as::<_, (i32,)>(QUERY).fetch_one(pool).await;
}
