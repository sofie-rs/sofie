-- Postgres cuts a longer role name to 63 bytes, so the name a module's role is
-- looked up by is cut the same way.
CREATE OR REPLACE FUNCTION module_role_name(module text) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT (CASE
        WHEN octet_length(current_database()) + 1 + octet_length(module) <= 63
            THEN current_database() || '.' || module
        ELSE left(md5(current_database()), 16) || '.' || module
    END)::name::text
$$;
