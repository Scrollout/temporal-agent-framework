-- Bounds each statement of the current transaction (is_local = true), e.g. the probe call
-- (spec 002, data-model.md InvariantProbe.statement_timeout). $1 timeout in milliseconds.
SELECT set_config('statement_timeout', $1, true) AS "statement_timeout!"
