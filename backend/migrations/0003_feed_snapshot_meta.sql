create table if not exists feed_snapshot_meta (
    feed_key text primary key,
    next_cursor text,
    fetched_at timestamptz not null default now()
);
