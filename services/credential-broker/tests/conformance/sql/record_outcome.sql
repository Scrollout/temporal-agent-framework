-- Conformance test (spec 002, T079): the outcome of one audit record. $1 id.
SELECT outcome FROM credential_use_records WHERE id = $1
