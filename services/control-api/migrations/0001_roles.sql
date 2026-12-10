-- Roles for the control_api database.
-- Source: specs/001-tracer-bullet/data-model.md, "Roles per database".
--
-- Roles are cluster-wide: create each one only if it is missing.
-- Both roles are NOLOGIN group roles. No password is stored here (constitution VIII).
-- Deploy grants the roles to the service LOGIN users, e.g.
--   GRANT control_api_migrator TO <migration login>;  (migration Job)
--   GRANT control_api_runtime  TO <service login>;    (control-api)
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'control_api_migrator') THEN
        CREATE ROLE control_api_migrator NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
    END IF;
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'control_api_runtime') THEN
        CREATE ROLE control_api_runtime NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
    END IF;
END
$$;

-- Database and schema access. Nobody else gets default rights.
DO $$
BEGIN
    EXECUTE format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database());
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO control_api_migrator, control_api_runtime',
                   current_database());
END
$$;

REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO control_api_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO control_api_migrator;
