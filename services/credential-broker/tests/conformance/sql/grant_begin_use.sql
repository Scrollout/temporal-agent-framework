-- Conformance test (spec 002, T079): undoes revoke_begin_use.sql (the grant of migration 0004).
GRANT EXECUTE ON FUNCTION begin_credential_use(text) TO credential_broker_runtime
