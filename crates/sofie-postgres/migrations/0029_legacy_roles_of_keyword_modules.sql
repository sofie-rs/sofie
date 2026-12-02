-- 0027 compared pg_identify_object's schema, which Postgres quotes, with the
-- bare schema name, so a module named as an SQL keyword (`order`, `user`)
-- seemed to hold objects beyond its schema and kept its server-wide role. The
-- same move, comparing the quoted name; a role 0027 already moved no longer
-- owns its schema and is not seen again.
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
                            OR identified.schema = quote_ident(module.nspname::text)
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
