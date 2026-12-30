-- Disposable fixture. Identity and route are host parameters, never extracted from the payload.
CREATE TABLE trial_views (
    principal text NOT NULL, route text NOT NULL, grid_id text NOT NULL,
    title text NOT NULL, layout jsonb NOT NULL,
    favorite boolean NOT NULL DEFAULT false, preferred boolean NOT NULL DEFAULT false,
    PRIMARY KEY (principal,route,grid_id,title)
);
CREATE UNIQUE INDEX one_default ON trial_views(principal,route,grid_id) WHERE preferred;
CREATE FUNCTION invoice_views(who text, page_path text, payload text) RETURNS text
LANGUAGE plpgsql AS $$
DECLARE
    args jsonb := payload::jsonb;
    g text := args->>'grid';
    op text := args->>'action';
    n text := args->>'name';
    body jsonb;
    result text;
BEGIN
    IF nullif(who,'') IS NULL OR nullif(page_path,'') IS NULL OR g IS NULL OR g NOT IN ('invoice','lines')
        OR op IS NULL OR args - ARRAY['grid','action','name','enabled','layout'] <> '{}'::jsonb
        OR octet_length(payload)>262144 THEN RAISE EXCEPTION 'Invalid view request'; END IF;
    IF op='list' THEN
        SELECT coalesce(jsonb_agg(jsonb_build_object('name',title,'favorite',favorite,'default',preferred)
            ORDER BY favorite DESC,title),'[]'::jsonb)::text INTO result FROM trial_views
            WHERE (principal,route,grid_id)=(who,page_path,g);
        RETURN result;
    END IF;
    IF n IS NULL OR n='' OR n<>btrim(n) OR length(n)>128 OR n ~ '[,:[:cntrl:]]'
        OR jsonb_typeof(args->'name') IS DISTINCT FROM 'string' THEN RAISE EXCEPTION 'Invalid name'; END IF;
    IF op='load' THEN
        SELECT layout::text INTO STRICT result FROM trial_views
            WHERE (principal,route,grid_id,title)=(who,page_path,g,n);
        RETURN result;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext(jsonb_build_array(who,page_path,g)::text));
    IF op='save' THEN
        body := (args->>'layout')::jsonb;
        IF jsonb_typeof(args->'layout') IS DISTINCT FROM 'string'
            OR jsonb_typeof(coalesce(body->'layout',body)->'cells') IS DISTINCT FROM 'array'
            OR jsonb_typeof(coalesce(body->'layout',body)->'sets') IS DISTINCT FROM 'array'
            THEN RAISE EXCEPTION 'Invalid layout'; END IF;
        INSERT INTO trial_views(principal,route,grid_id,title,layout) VALUES(who,page_path,g,n,body)
            ON CONFLICT(principal,route,grid_id,title) DO UPDATE SET layout=excluded.layout;
    ELSIF op='delete' THEN
        DELETE FROM trial_views WHERE (principal,route,grid_id,title)=(who,page_path,g,n);
    ELSIF op IN ('favorite','default') AND jsonb_typeof(args->'enabled')='boolean' THEN
        IF op='default' AND (args->>'enabled')::boolean THEN
            UPDATE trial_views SET preferred=false WHERE (principal,route,grid_id)=(who,page_path,g);
        END IF;
        UPDATE trial_views SET
            preferred=CASE WHEN op='default' THEN (args->>'enabled')::boolean ELSE preferred END,
            favorite=CASE WHEN op='favorite' THEN (args->>'enabled')::boolean ELSE favorite END
            WHERE (principal,route,grid_id,title)=(who,page_path,g,n);
    ELSE RAISE EXCEPTION 'Invalid operation'; END IF;
    IF NOT FOUND THEN RAISE EXCEPTION 'Unknown view'; END IF;
    RETURN 'true';
END $$;
