SELECT $1::timestamptz > now() AND $1::timestamptz <= now() + interval '1 day'
