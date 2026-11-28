create table if not exists articles (
    id text primary key,
    title text not null,
    url text not null,
    source_name text not null,
    source_icon_url text,
    published_at timestamptz not null,
    read_time_minutes integer,
    tags text[] not null default '{}',
    upvotes_count integer not null default 0,
    comments_count integer not null default 0,
    fetched_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index if not exists articles_published_at_idx on articles (published_at desc);

create table if not exists feed_snapshots (
    feed_key text not null,
    position integer not null,
    article_id text not null references articles(id) on delete cascade,
    fetched_at timestamptz not null default now(),
    primary key (feed_key, position)
);

create index if not exists feed_snapshots_article_id_idx on feed_snapshots (article_id);
