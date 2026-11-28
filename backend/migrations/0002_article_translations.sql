alter table articles
    add column if not exists translated_title text,
    add column if not exists translation_status text not null default 'pending'
        check (translation_status in ('pending', 'ready', 'failed'));
