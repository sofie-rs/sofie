-- Roles belong to the whole server, so two apps with a module of the same name
-- on one server shared its role and each other's grants. A module's role is
-- now named after the database too; an identifier holds 63 bytes, so a long
-- database name is replaced by its digest.
CREATE FUNCTION module_role_name(module text) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN octet_length(current_database()) + 1 + octet_length(module) <= 63
            THEN current_database() || '.' || module
        ELSE left(md5(current_database()), 16) || '.' || module
    END
$$;

CREATE OR REPLACE FUNCTION module_role(module text) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    role text := sofie.module_role_name(module);
BEGIN
    BEGIN
        EXECUTE format('CREATE ROLE %I NOLOGIN', role);
    EXCEPTION
        WHEN duplicate_object OR unique_violation THEN NULL;
    END;
    BEGIN
        EXECUTE format('GRANT %I TO CURRENT_USER', role);
    EXCEPTION
        WHEN unique_violation THEN NULL;
    END;
    EXECUTE format('ALTER SCHEMA %I OWNER TO %I', module, role);
    EXECUTE format('GRANT ALL ON ALL TABLES IN SCHEMA %I TO %I', module, role);
    EXECUTE format(
        'ALTER DEFAULT PRIVILEGES IN SCHEMA %I GRANT ALL ON TABLES TO %I', module, role
    );
    EXECUTE format('GRANT USAGE ON SCHEMA sofie TO %I', role);
    EXECUTE format('GRANT INSERT ON sofie.messages TO %I', role);
    EXECUTE format('GRANT SELECT, INSERT ON sofie.history TO %I', role);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON sofie.idempotency TO %I', role);
    EXECUTE format('GRANT SELECT ON sofie.flags TO %I', role);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE ON sofie.mirror_forgotten TO %I', role);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON sofie.previous_slug TO %I', role);
END
$$;

-- A role made before is named as its schema and owns it. This database's
-- objects and grants move to the new role; the old one is dropped once no
-- other database still holds anything of it and this login may drop it. Only
-- a role sofie made counts: it may write sofie.messages and holds nothing here
-- beyond its module's schema and grants on sofie's tables. A login's own
-- schema, or a group role an administrator made of the same name, is left.
DO $$
DECLARE
    legacy record;
BEGIN
    FOR legacy IN
        SELECT module.nspname::text AS name FROM pg_namespace AS module
        JOIN pg_roles AS owner ON owner.oid = module.nspowner
        WHERE owner.rolname = module.nspname::text AND NOT owner.rolcanlogin
            AND module.nspname::text IN (
                SELECT recorded.module FROM sofie.migrations AS recorded
                WHERE recorded.module <> 'sofie'
            )
            AND EXISTS (
                SELECT FROM pg_class AS messages, aclexplode(messages.relacl) AS granted
                WHERE messages.oid = 'sofie.messages'::regclass
                    AND granted.grantee = owner.oid AND granted.privilege_type = 'INSERT'
            )
            AND NOT EXISTS (
                SELECT FROM pg_shdepend AS held,
                    pg_identify_object(held.classid, held.objid, held.objsubid) AS identified
                WHERE held.refclassid = 'pg_authid'::regclass AND held.refobjid = owner.oid
                    AND held.dbid IN (
                        0, (SELECT oid FROM pg_database WHERE datname = current_database())
                    )
                    AND NOT (
                        held.dbid <> 0 AND (
                            held.classid = 'pg_namespace'::regclass AND held.objid = module.oid
                            OR identified.schema = module.nspname::text
                            OR held.classid = 'pg_default_acl'::regclass AND held.objid IN (
                                SELECT oid FROM pg_default_acl
                                WHERE defaclnamespace = module.oid
                            )
                            OR held.deptype = 'a' AND (
                                held.classid = 'pg_namespace'::regclass
                                    AND held.objid = 'sofie'::regnamespace
                                OR identified.schema = 'sofie'
                            )
                        )
                    )
            )
    LOOP
        PERFORM sofie.module_role(legacy.name);
        EXECUTE format(
            'REASSIGN OWNED BY %I TO %I', legacy.name, sofie.module_role_name(legacy.name)
        );
        EXECUTE format('DROP OWNED BY %I', legacy.name);
        BEGIN
            EXECUTE format('DROP ROLE %I', legacy.name);
        EXCEPTION
            WHEN dependent_objects_still_exist OR insufficient_privilege THEN NULL;
        END;
    END LOOP;
END
$$;
