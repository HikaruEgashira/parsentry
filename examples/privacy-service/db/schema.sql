CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  birthdate TEXT,              -- collected at signup
  deleted_at TEXT              -- soft delete: rows are kept
);

CREATE TABLE notes (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  body TEXT NOT NULL
);

CREATE TABLE access_logs (
  id INTEGER PRIMARY KEY,
  ip TEXT NOT NULL,
  path TEXT NOT NULL,
  at TEXT NOT NULL             -- no retention job exists
);
