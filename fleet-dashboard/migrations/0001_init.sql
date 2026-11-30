-- SPDX-License-Identifier: Apache-2.0
-- Initial fleet schema. Personal data is not stored anywhere in this schema.

CREATE TABLE tenants (
  id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 128),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE oem_brands (
  slug          text PRIMARY KEY
                CHECK (char_length(slug) BETWEEN 2 AND 32
                       AND slug ~ '^[a-z][a-z0-9]*(-[a-z0-9]+)*$'),
  tenant_id     uuid NOT NULL REFERENCES tenants (id) ON DELETE RESTRICT,
  rollout_stage text NOT NULL DEFAULT 'canary' CHECK (rollout_stage IN ('canary', 'stable', 'oem')),
  created_at    timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE licenses (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  license_id    text NOT NULL UNIQUE CHECK (license_id ~ '^lic-[0-9a-f]{32}$'),
  tenant_id     uuid NOT NULL REFERENCES tenants (id) ON DELETE RESTRICT,
  oem_slug      text NOT NULL REFERENCES oem_brands (slug) ON DELETE RESTRICT,
  max_seats     integer NOT NULL CHECK (max_seats BETWEEN 1 AND 100000),
  issued_at     timestamptz NOT NULL,
  expires_at    timestamptz NOT NULL,
  hardware_hash text CHECK (hardware_hash IS NULL OR hardware_hash ~ '^[0-9a-f]{64}$'),
  feature_flags text[] NOT NULL DEFAULT '{}',
  revoked_at    timestamptz,
  revoke_reason text CHECK (revoke_reason IS NULL OR char_length(revoke_reason) <= 200),
  CHECK (expires_at > issued_at)
);

CREATE TABLE seats (
  id                      uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  license_id              uuid NOT NULL REFERENCES licenses (id) ON DELETE CASCADE,
  device_fingerprint_hash text NOT NULL CHECK (device_fingerprint_hash ~ '^[0-9a-f]{64}$'),
  seat_token_hash         text NOT NULL CHECK (seat_token_hash ~ '^[0-9a-f]{64}$'),
  first_seen              timestamptz NOT NULL DEFAULT now(),
  last_seen               timestamptz NOT NULL DEFAULT now(),
  revoked_at              timestamptz,
  UNIQUE (license_id, device_fingerprint_hash)
);
CREATE UNIQUE INDEX seats_token_hash_idx ON seats (seat_token_hash);
CREATE INDEX seats_last_seen_idx ON seats (last_seen DESC, id DESC);

-- Only allowlisted, validated heartbeat fields are stored here.
CREATE TABLE telemetry_snapshots (
  id            bigserial PRIMARY KEY,
  seat_id       uuid NOT NULL REFERENCES seats (id) ON DELETE CASCADE,
  received_at   timestamptz NOT NULL DEFAULT now(),
  payload       jsonb NOT NULL,
  os_version    text NOT NULL,
  apt_channel   text NOT NULL,
  license_status text NOT NULL
);
CREATE INDEX telemetry_seat_time_idx ON telemetry_snapshots (seat_id, received_at DESC, id DESC);

CREATE TABLE admin_api_keys (
  id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 64),
  key_hash   text NOT NULL UNIQUE CHECK (key_hash ~ '^[0-9a-f]{64}$'),
  created_at timestamptz NOT NULL DEFAULT now(),
  revoked_at timestamptz
);

CREATE TABLE audit_logs (
  id           bigserial PRIMARY KEY,
  at           timestamptz NOT NULL DEFAULT now(),
  actor_key_id uuid REFERENCES admin_api_keys (id) ON DELETE SET NULL,
  action       text NOT NULL CHECK (char_length(action) BETWEEN 1 AND 64),
  target       text NOT NULL CHECK (char_length(target) BETWEEN 1 AND 128),
  detail       jsonb NOT NULL DEFAULT '{}'::jsonb
);

-- The audit log is append-only, even for the application's own database role.
CREATE FUNCTION audit_logs_append_only() RETURNS trigger AS $$
BEGIN
  RAISE EXCEPTION 'audit_logs is append-only';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER audit_logs_no_update BEFORE UPDATE OR DELETE ON audit_logs
  FOR EACH ROW EXECUTE FUNCTION audit_logs_append_only();
