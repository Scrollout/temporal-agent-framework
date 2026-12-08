-- Roles for the credential_broker database.
-- Source: specs/001-tracer-bullet/data-model.md, "Roles per database".
--
-- Roles are cluster-wide: create each one only if it is missing.
-- Both roles are NOLOGIN group roles. No password is stored here (constitution VIII).
-- Deploy grants the roles to the service LOGIN users, e.g.
--   GRANT credential_broker_migrator TO <migration login>;  (migration Job)
--   GRANT credential_broker_runtime  TO <service login>;    (credential-broker)
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'credential_broker_migrator') THEN
        CREATE ROLE credential_broker_migrator NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
    END IF;
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'credential_broker_runtime') THEN
        CREATE ROLE credential_broker_runtime NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
    END IF;
END
$$;

-- Database and schema access. Nobody else gets default rights.
DO $$
BEGIN
    EXECUTE format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database());
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO credential_broker_migrator, credential_broker_runtime',
                   current_database());
END
$$;

REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO credential_broker_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO credential_broker_migrator;
