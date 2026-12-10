-- Test fixture: every insert into credential_use_records fails, whatever role or function writes it.
DO $fixture$
BEGIN
    EXECUTE $f$
        CREATE FUNCTION test_fail_audit_insert() RETURNS trigger LANGUAGE plpgsql AS $b$
        BEGIN
            RAISE EXCEPTION 'audit insert disabled by test';
        END
        $b$
    $f$;
    EXECUTE 'CREATE TRIGGER test_fail_audit_insert BEFORE INSERT ON credential_use_records '
            'FOR EACH ROW EXECUTE FUNCTION test_fail_audit_insert()';
END
$fixture$
