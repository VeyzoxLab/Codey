begin;
create table public.user_profiles (
  user_id uuid primary key references auth.users(id) on delete cascade,
  display_name text, avatar_url text, settings jsonb not null default '{}',
  updated_at timestamptz not null default now()
);
create table public.user_tasks (
  user_id uuid not null references auth.users(id) on delete cascade,
  id uuid not null, title text not null, tag text, date text, priority smallint,
  done boolean, status text, note text, subtasks jsonb,
  deleted boolean not null default false, updated_ms bigint not null,
  updated_at timestamptz not null default now(),
  primary key(user_id, id)
);
alter table public.user_profiles enable row level security;
alter table public.user_tasks enable row level security;
revoke all on public.user_profiles, public.user_tasks from public, anon, authenticated;
grant select, insert, update on public.user_profiles, public.user_tasks to authenticated;
create policy own_profile on public.user_profiles for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
create policy own_tasks on public.user_tasks for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
commit;
