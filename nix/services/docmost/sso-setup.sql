SET client_min_messages = warning;
CREATE EXTENSION IF NOT EXISTS pgcrypto;
INSERT INTO users (email, name, role, workspace_id, email_verified_at)
SELECT :'svc', 'Neo SSO', 'admin', w.id, now()
FROM (SELECT id FROM workspaces ORDER BY created_at LIMIT 1) w
WHERE NOT EXISTS (
  SELECT 1 FROM users u WHERE u.email = :'svc' AND u.workspace_id = w.id
);
-- pgcrypto only reads $2a$; Docmost's $2b$ hashes are the same bcrypt.
UPDATE users SET password = crypt(p.pw, gen_salt('bf', 12))
FROM (
  SELECT id, encode(hmac(lower(email), :'key', 'sha256'), 'hex') AS pw
  FROM users WHERE deleted_at IS NULL
) p
WHERE users.id = p.id
  AND (
    users.password IS NULL
    OR users.password NOT LIKE '$2_$%'
    OR overlay(users.password placing '$2a$' from 1 for 4)
      <> crypt(p.pw, overlay(users.password placing '$2a$' from 1 for 4))
  );
