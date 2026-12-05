-- The service account is always owner or admin. If it no longer looks
-- like one, role names changed: stop before the DELETE revokes everyone.
-- psql does not expand :'svc' inside $$, so the address is filled in by Nix.
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM users WHERE email = '@serviceEmail@')
    AND NOT EXISTS (
      SELECT 1 FROM users
      WHERE email = '@serviceEmail@' AND role IN ('owner', 'admin')
    ) THEN
    RAISE EXCEPTION 'service account is not owner or admin: Docmost roles changed?';
  END IF;
END $$;
DELETE FROM space_members m
USING users s
WHERE s.email = :'svc'
  AND m.added_by_id = s.id
  AND m.user_id <> s.id
  AND NOT EXISTS (
    SELECT 1 FROM users a
    WHERE a.id = m.user_id
      AND a.role IN ('owner', 'admin')
      AND a.deleted_at IS NULL
      AND a.deactivated_at IS NULL
  );
INSERT INTO space_members (user_id, space_id, role, added_by_id)
SELECT a.id, sp.id, 'admin', s.id
FROM users s
JOIN users a ON a.workspace_id = s.workspace_id AND a.id <> s.id
JOIN spaces sp ON sp.workspace_id = s.workspace_id
WHERE s.email = :'svc'
  AND a.role IN ('owner', 'admin')
  AND a.deleted_at IS NULL
  AND a.deactivated_at IS NULL
  AND sp.deleted_at IS NULL
  AND sp.is_personal IS NOT TRUE
ON CONFLICT (space_id, user_id) DO UPDATE
SET role = 'admin', added_by_id = EXCLUDED.added_by_id, updated_at = now()
WHERE space_members.role <> 'admin';
