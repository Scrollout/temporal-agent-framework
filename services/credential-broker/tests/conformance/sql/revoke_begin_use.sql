-- Conformance test (spec 002, T079): the model step `beginUseFails`. The pending insert of the proxy
-- fails (42501) until grant_begin_use.sql runs. As the admin; test only.
REVOKE EXECUTE ON FUNCTION begin_credential_use(text) FROM credential_broker_runtime
