-- Test fault: from now on no run can be stored `stopped` (T194). NOT VALID skips existing rows.
ALTER TABLE runs ADD CONSTRAINT test_block_stopped CHECK (state <> 'stopped') NOT VALID
