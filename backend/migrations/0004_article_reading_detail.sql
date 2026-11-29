alter table articles
    add column if not exists comments_permalink text,
    add column if not exists original_summary text,
    add column if not exists summary_source text
        check (summary_source in ('daily_dev', 'article_fallback')),
    add column if not exists translated_summary text,
    add column if not exists community_summary text,
    add column if not exists detail_status text not null default 'none'
        check (detail_status in ('none', 'ready', 'failed'));
