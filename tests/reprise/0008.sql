--
-- PostgreSQL database dump
--


-- Dumped from database version 17.10
-- Dumped by pg_dump version 17.10

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: api_tokens; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.api_tokens (
    id bigint NOT NULL,
    project_id bigint NOT NULL,
    name text NOT NULL,
    scope text NOT NULL,
    token_hash bytea NOT NULL,
    created_by bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    last_used_at timestamp with time zone,
    revoked_at timestamp with time zone,
    CONSTRAINT api_tokens_scope_check CHECK ((scope = ANY (ARRAY['read'::text, 'ingest'::text, 'admin'::text])))
);


--
-- Name: api_tokens_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.api_tokens ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.api_tokens_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: audience_archive_breakdowns; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.audience_archive_breakdowns (
    project_id bigint NOT NULL,
    day date NOT NULL,
    dimension text NOT NULL,
    label text NOT NULL,
    visitors bigint NOT NULL,
    sessions bigint NOT NULL,
    pageviews bigint NOT NULL,
    bounces bigint NOT NULL,
    hits bigint NOT NULL
);


--
-- Name: audience_archive_days; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.audience_archive_days (
    project_id bigint NOT NULL,
    day date NOT NULL,
    sessions bigint NOT NULL,
    visitors bigint NOT NULL,
    pageviews bigint NOT NULL,
    events bigint NOT NULL,
    bounces bigint NOT NULL,
    seconds double precision NOT NULL
);


--
-- Name: events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.events_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events (
    project_id bigint NOT NULL,
    ts timestamp with time zone NOT NULL,
    id bigint DEFAULT nextval('public.events_id_seq'::regclass) NOT NULL,
    session_id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    day date NOT NULL,
    kind smallint NOT NULL,
    name text,
    host text DEFAULT ''::text NOT NULL,
    path text DEFAULT ''::text NOT NULL,
    title text,
    props jsonb
)
PARTITION BY RANGE (ts);


--
-- Name: events_y2026m05; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events_y2026m05 (
    project_id bigint NOT NULL,
    ts timestamp with time zone NOT NULL,
    id bigint DEFAULT nextval('public.events_id_seq'::regclass) NOT NULL,
    session_id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    day date NOT NULL,
    kind smallint NOT NULL,
    name text,
    host text DEFAULT ''::text NOT NULL,
    path text DEFAULT ''::text NOT NULL,
    title text,
    props jsonb
);


--
-- Name: events_y2026m10; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events_y2026m10 (
    project_id bigint NOT NULL,
    ts timestamp with time zone NOT NULL,
    id bigint DEFAULT nextval('public.events_id_seq'::regclass) NOT NULL,
    session_id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    day date NOT NULL,
    kind smallint NOT NULL,
    name text,
    host text DEFAULT ''::text NOT NULL,
    path text DEFAULT ''::text NOT NULL,
    title text,
    props jsonb
);


--
-- Name: events_y2026m11; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events_y2026m11 (
    project_id bigint NOT NULL,
    ts timestamp with time zone NOT NULL,
    id bigint DEFAULT nextval('public.events_id_seq'::regclass) NOT NULL,
    session_id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    day date NOT NULL,
    kind smallint NOT NULL,
    name text,
    host text DEFAULT ''::text NOT NULL,
    path text DEFAULT ''::text NOT NULL,
    title text,
    props jsonb
);


--
-- Name: events_y2026m12; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events_y2026m12 (
    project_id bigint NOT NULL,
    ts timestamp with time zone NOT NULL,
    id bigint DEFAULT nextval('public.events_id_seq'::regclass) NOT NULL,
    session_id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    day date NOT NULL,
    kind smallint NOT NULL,
    name text,
    host text DEFAULT ''::text NOT NULL,
    path text DEFAULT ''::text NOT NULL,
    title text,
    props jsonb
);


--
-- Name: funnels; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.funnels (
    id bigint NOT NULL,
    project_id bigint NOT NULL,
    name text NOT NULL,
    steps jsonb NOT NULL,
    created_by bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    deleted_at timestamp with time zone
);


--
-- Name: funnels_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.funnels ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.funnels_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: goals; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.goals (
    id bigint NOT NULL,
    project_id bigint NOT NULL,
    name text NOT NULL,
    kind text NOT NULL,
    value text NOT NULL,
    deleted_at timestamp with time zone,
    CONSTRAINT goals_kind_check CHECK ((kind = ANY (ARRAY['page'::text, 'page_prefix'::text, 'event'::text, 'matomo'::text])))
);


--
-- Name: goals_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.goals ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.goals_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: matomo_imported_visits; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.matomo_imported_visits (
    project_id bigint NOT NULL,
    matomo_site_id integer NOT NULL,
    visit_id bigint NOT NULL
);


--
-- Name: memberships; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.memberships (
    org_id bigint NOT NULL,
    user_id bigint NOT NULL,
    role text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT memberships_role_check CHECK ((role = ANY (ARRAY['owner'::text, 'admin'::text, 'member'::text, 'viewer'::text])))
);


--
-- Name: organizations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.organizations (
    id bigint NOT NULL,
    name text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: organizations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.organizations ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.organizations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: projects; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.projects (
    id bigint NOT NULL,
    org_id bigint NOT NULL,
    name text NOT NULL,
    public_key text NOT NULL,
    timezone text DEFAULT 'UTC'::text NOT NULL,
    domains text[] DEFAULT '{}'::text[] NOT NULL,
    settings jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    archived_at timestamp with time zone,
    matomo_site_id integer,
    audience_retention_days integer DEFAULT 395 NOT NULL,
    CONSTRAINT projects_audience_retention_days_check CHECK (((audience_retention_days >= 1) AND (audience_retention_days <= 800))),
    CONSTRAINT projects_matomo_site_id_check CHECK ((matomo_site_id > 0))
);


--
-- Name: projects_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.projects ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.projects_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: recordings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.recordings (
    project_id bigint NOT NULL,
    id text NOT NULL,
    visitor_id bigint NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    active_ms bigint DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    chunks integer DEFAULT 0 NOT NULL,
    bytes bigint DEFAULT 0 NOT NULL,
    raw_bytes bigint DEFAULT 0 NOT NULL,
    clicks integer DEFAULT 0 NOT NULL,
    pages integer DEFAULT 0 NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    view_w integer,
    view_h integer,
    last_action_ms bigint
);


--
-- Name: schema_migrations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.schema_migrations (
    version integer NOT NULL,
    name text NOT NULL,
    applied_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    identified boolean DEFAULT false NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    day date NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    exit_path text DEFAULT ''::text NOT NULL,
    pageviews integer DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    channel smallint DEFAULT 0 NOT NULL,
    referrer_host text,
    utm_source text,
    utm_medium text,
    utm_campaign text,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    lang text,
    screen_w integer,
    country text
)
PARTITION BY RANGE (started_at);


--
-- Name: sessions_y2026m05; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions_y2026m05 (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    identified boolean DEFAULT false NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    day date NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    exit_path text DEFAULT ''::text NOT NULL,
    pageviews integer DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    channel smallint DEFAULT 0 NOT NULL,
    referrer_host text,
    utm_source text,
    utm_medium text,
    utm_campaign text,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    lang text,
    screen_w integer,
    country text
);


--
-- Name: sessions_y2026m10; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions_y2026m10 (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    identified boolean DEFAULT false NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    day date NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    exit_path text DEFAULT ''::text NOT NULL,
    pageviews integer DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    channel smallint DEFAULT 0 NOT NULL,
    referrer_host text,
    utm_source text,
    utm_medium text,
    utm_campaign text,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    lang text,
    screen_w integer,
    country text
);


--
-- Name: sessions_y2026m11; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions_y2026m11 (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    identified boolean DEFAULT false NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    day date NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    exit_path text DEFAULT ''::text NOT NULL,
    pageviews integer DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    channel smallint DEFAULT 0 NOT NULL,
    referrer_host text,
    utm_source text,
    utm_medium text,
    utm_campaign text,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    lang text,
    screen_w integer,
    country text
);


--
-- Name: sessions_y2026m12; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions_y2026m12 (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    visitor_id bigint NOT NULL,
    identified boolean DEFAULT false NOT NULL,
    started_at timestamp with time zone NOT NULL,
    last_at timestamp with time zone NOT NULL,
    day date NOT NULL,
    entry_host text DEFAULT ''::text NOT NULL,
    entry_path text DEFAULT ''::text NOT NULL,
    exit_path text DEFAULT ''::text NOT NULL,
    pageviews integer DEFAULT 0 NOT NULL,
    events integer DEFAULT 0 NOT NULL,
    channel smallint DEFAULT 0 NOT NULL,
    referrer_host text,
    utm_source text,
    utm_medium text,
    utm_campaign text,
    device smallint DEFAULT 0 NOT NULL,
    browser text DEFAULT ''::text NOT NULL,
    os text DEFAULT ''::text NOT NULL,
    lang text,
    screen_w integer,
    country text
);


--
-- Name: user_sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_sessions (
    token_hash bytea NOT NULL,
    user_id bigint NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    last_seen_at timestamp with time zone DEFAULT now() NOT NULL
);


--
-- Name: users; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.users (
    id bigint NOT NULL,
    email text NOT NULL,
    name text DEFAULT ''::text NOT NULL,
    password_hash text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    disabled_at timestamp with time zone
);


--
-- Name: users_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.users ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.users_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: visitor_salts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.visitor_salts (
    day date NOT NULL,
    salt bytea NOT NULL
);


--
-- Name: visitors; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.visitors (
    project_id bigint NOT NULL,
    id bigint NOT NULL,
    distinct_id text NOT NULL,
    first_seen timestamp with time zone NOT NULL,
    last_seen timestamp with time zone NOT NULL,
    first_day date NOT NULL,
    sessions integer DEFAULT 0 NOT NULL,
    traits jsonb DEFAULT '{}'::jsonb NOT NULL
);


--
-- Name: events_y2026m05; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ATTACH PARTITION public.events_y2026m05 FOR VALUES FROM ('2026-05-01 00:00:00+00') TO ('2026-06-01 00:00:00+00');


--
-- Name: events_y2026m10; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ATTACH PARTITION public.events_y2026m10 FOR VALUES FROM ('2026-10-01 00:00:00+00') TO ('2026-11-01 00:00:00+00');


--
-- Name: events_y2026m11; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ATTACH PARTITION public.events_y2026m11 FOR VALUES FROM ('2026-11-01 00:00:00+00') TO ('2026-12-01 00:00:00+00');


--
-- Name: events_y2026m12; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ATTACH PARTITION public.events_y2026m12 FOR VALUES FROM ('2026-12-01 00:00:00+00') TO ('2027-01-01 00:00:00+00');


--
-- Name: sessions_y2026m05; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ATTACH PARTITION public.sessions_y2026m05 FOR VALUES FROM ('2026-05-01 00:00:00+00') TO ('2026-06-01 00:00:00+00');


--
-- Name: sessions_y2026m10; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ATTACH PARTITION public.sessions_y2026m10 FOR VALUES FROM ('2026-10-01 00:00:00+00') TO ('2026-11-01 00:00:00+00');


--
-- Name: sessions_y2026m11; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ATTACH PARTITION public.sessions_y2026m11 FOR VALUES FROM ('2026-11-01 00:00:00+00') TO ('2026-12-01 00:00:00+00');


--
-- Name: sessions_y2026m12; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ATTACH PARTITION public.sessions_y2026m12 FOR VALUES FROM ('2026-12-01 00:00:00+00') TO ('2027-01-01 00:00:00+00');


--
-- Data for Name: api_tokens; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.api_tokens (id, project_id, name, scope, token_hash, created_by, created_at, last_used_at, revoked_at) FROM stdin;
\.


--
-- Data for Name: audience_archive_breakdowns; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions, pageviews, bounces, hits) FROM stdin;
2	2026-11-20	browser	Chrome	3	3	4	2	0
2	2026-11-20	channel	0	3	3	4	2	0
2	2026-11-20	device	1	3	3	4	2	0
2	2026-11-20	entry	/	1	1	1	1	0
2	2026-11-20	entry	/anonyme	1	1	2	0	0
2	2026-11-20	entry	/depart	1	1	1	1	0
2	2026-11-20	exit	/	1	1	1	1	0
2	2026-11-20	exit	/anonyme/suite	1	1	2	0	0
2	2026-11-20	exit	/depart	1	1	1	1	0
2	2026-11-20	lang		3	3	4	2	0
2	2026-11-20	os	Windows	3	3	4	2	0
2	2026-11-20	referrer		3	3	4	2	0
2	2026-11-20	utm_campaign		3	3	4	2	0
2	2026-11-20	utm_medium		3	3	4	2	0
2	2026-11-20	utm_source		3	3	4	2	0
2	2026-11-20	custom_event	Achat	1	1	0	0	1
2	2026-11-20	custom_event	outlink	1	1	0	0	1
2	2026-11-20	event	Achat	1	1	0	0	1
2	2026-11-20	event	matomo_goal	1	1	0	0	1
2	2026-11-20	event	outlink	1	1	0	0	2
2	2026-11-20	page	/	1	1	0	0	1
2	2026-11-20	page	/anonyme	1	1	0	0	1
2	2026-11-20	page	/anonyme/suite	1	1	0	0	1
2	2026-11-20	page	/depart	1	1	0	0	1
2	2026-11-21	browser	Chrome	3	3	4	2	0
2	2026-11-21	channel	0	3	3	4	2	0
2	2026-11-21	device	1	3	3	4	2	0
2	2026-11-21	entry	/	1	1	1	1	0
2	2026-11-21	entry	/anonyme	1	1	2	0	0
2	2026-11-21	entry	/depart	1	1	1	1	0
2	2026-11-21	exit	/	1	1	1	1	0
2	2026-11-21	exit	/anonyme/suite	1	1	2	0	0
2	2026-11-21	exit	/depart	1	1	1	1	0
2	2026-11-21	lang		3	3	4	2	0
2	2026-11-21	os	Windows	3	3	4	2	0
2	2026-11-21	referrer		3	3	4	2	0
2	2026-11-21	utm_campaign		3	3	4	2	0
2	2026-11-21	utm_medium		3	3	4	2	0
2	2026-11-21	utm_source		3	3	4	2	0
2	2026-11-21	custom_event	Achat	1	1	0	0	1
2	2026-11-21	custom_event	outlink	1	1	0	0	1
2	2026-11-21	event	Achat	1	1	0	0	1
2	2026-11-21	event	matomo_goal	1	1	0	0	1
2	2026-11-21	event	outlink	1	1	0	0	2
2	2026-11-21	page	/	1	1	0	0	1
2	2026-11-21	page	/anonyme	1	1	0	0	1
2	2026-11-21	page	/anonyme/suite	1	1	0	0	1
2	2026-11-21	page	/depart	1	1	0	0	1
\.


--
-- Data for Name: audience_archive_days; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.audience_archive_days (project_id, day, sessions, visitors, pageviews, events, bounces, seconds) FROM stdin;
2	2026-11-20	3	3	4	8	2	300
2	2026-11-21	3	3	4	8	2	300
\.


--
-- Data for Name: events_y2026m05; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.events_y2026m05 (project_id, ts, id, session_id, visitor_id, day, kind, name, host, path, title, props) FROM stdin;
1	2026-05-04 12:00:00+00	1	129865769515820946	6446161339810236477	2026-05-04	0	\N	demo.test	/	Page /	\N
1	2026-05-05 12:00:00+00	2	7642310583303724935	6575153306945103130	2026-05-05	0	\N	demo.test	/	Page /	\N
1	2026-05-09 12:00:00+00	3	9190504300094235688	5141165393339570953	2026-05-09	0	\N	demo.test	/	Page /	\N
1	2026-05-11 12:00:00+00	4	308917732597355874	6446161339810236477	2026-05-11	0	\N	demo.test	/	Page /	\N
1	2026-05-11 12:00:00+00	5	6984684688314645842	4900783932596726097	2026-05-11	0	\N	demo.test	/	Page /	\N
1	2026-05-11 12:00:00+00	6	9042264300203481018	2959738203861307680	2026-05-11	0	\N	demo.test	/	Page /	\N
1	2026-05-12 12:00:00+00	7	5179262766787716943	6446161339810236477	2026-05-12	0	\N	demo.test	/	Page /	\N
1	2026-05-17 12:00:00+00	8	1446216531327022758	4900783932596726097	2026-05-17	0	\N	demo.test	/	Page /	\N
1	2026-05-18 12:00:00+00	9	8940100786363210354	6446161339810236477	2026-05-18	0	\N	demo.test	/	Page /	\N
1	2026-05-19 12:00:00+00	10	2557611699870708859	6575153306945103130	2026-05-19	0	\N	demo.test	/	Page /	\N
1	2026-05-25 12:00:00+00	11	2007578758263691502	4900783932596726097	2026-05-25	0	\N	demo.test	/	Page /	\N
1	2026-05-26 12:00:00+00	12	3487664934973408913	6446161339810236477	2026-05-26	0	\N	demo.test	/	Page /	\N
\.


--
-- Data for Name: events_y2026m10; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.events_y2026m10 (project_id, ts, id, session_id, visitor_id, day, kind, name, host, path, title, props) FROM stdin;
1	2026-10-31 23:50:00+00	13	1160156349843865939	3669339766224661915	2026-11-01	0	\N	demo.test	/	Page /	\N
\.


--
-- Data for Name: events_y2026m11; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.events_y2026m11 (project_id, ts, id, session_id, visitor_id, day, kind, name, host, path, title, props) FROM stdin;
1	2026-11-01 00:05:00+00	14	1160156349843865939	3669339766224661915	2026-11-01	0	\N	demo.test	/produits	Page /produits	\N
1	2026-11-02 00:35:58+00	15	5546944459235013198	96174775827041434	2026-11-02	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-02 00:37:25+00	16	5546944459235013198	96174775827041434	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 00:40:41+00	17	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 00:40:54+00	18	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 00:41:10+00	19	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 00:42:37+00	20	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 00:42:47+00	21	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 00:43:10+00	22	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 00:43:15+00	23	3293626438795137836	6449524689421444948	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 00:53:37+00	24	7055817240028083075	3102270599083847739	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 00:53:46+00	25	7055817240028083075	3102270599083847739	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 00:53:55+00	26	7055817240028083075	3102270599083847739	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 01:51:17+00	27	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 01:52:14+00	28	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 01:53:23+00	29	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 01:54:20+00	30	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 01:55:19+00	31	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 01:55:24+00	32	3977003165344385755	1793058355655157870	2026-11-02	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-02 01:56:18+00	33	3977003165344385755	1793058355655157870	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 02:02:36+00	34	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 02:02:49+00	35	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 02:02:57+00	36	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 02:03:59+00	37	3098682063182471633	9123966817918758051	2026-11-02	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-02 02:04:41+00	38	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 02:05:18+00	39	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/commande	Commande	\N
1	2026-11-02 02:05:42+00	40	3098682063182471633	9123966817918758051	2026-11-02	0	\N	demo.test	/merci	Merci	\N
1	2026-11-02 04:16:52+00	41	7113398834808644046	8524813118852042358	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 04:17:39+00	42	7113398834808644046	8524813118852042358	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 04:19:08+00	43	7113398834808644046	8524813118852042358	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 04:20:30+00	44	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 04:20:40+00	45	7113398834808644046	8524813118852042358	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 04:21:56+00	46	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 04:22:57+00	47	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 04:23:04+00	48	3339289504141954957	660484540135778500	2026-11-02	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-02 04:23:38+00	49	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 04:24:42+00	50	3339289504141954957	660484540135778500	2026-11-02	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-02 04:25:38+00	51	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 04:26:44+00	52	3339289504141954957	660484540135778500	2026-11-02	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-02 04:27:14+00	53	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 04:27:23+00	54	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 04:27:59+00	55	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/commande	Commande	\N
1	2026-11-02 04:28:33+00	56	3339289504141954957	660484540135778500	2026-11-02	0	\N	demo.test	/merci	Merci	\N
1	2026-11-02 06:16:48+00	57	4403808199800980303	7904440712495152445	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 07:20:52+00	58	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 07:21:50+00	59	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 07:22:55+00	60	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 07:23:49+00	61	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 07:24:16+00	62	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 07:25:40+00	63	2737390493032712739	5000329884033495694	2026-11-02	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-02 07:25:57+00	64	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 07:26:05+00	65	2737390493032712739	5000329884033495694	2026-11-02	0	\N	demo.test	/commande	Commande	\N
1	2026-11-02 08:48:55+00	66	3665747917335304074	8536521327674179562	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 10:21:31+00	67	3301570983280166514	8533322951681397718	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 10:22:10+00	68	3301570983280166514	8533322951681397718	2026-11-02	0	\N	demo.test	/contact	Contact	\N
1	2026-11-02 10:34:49+00	69	5374353461114032491	7067445388902823711	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 10:51:05+00	70	8421048142084184378	5635746957887490118	2026-11-02	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-02 11:21:55+00	71	3690906939449093661	65871706946051770	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 11:31:53+00	72	2395387154859236556	6433988561486492615	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 11:33:09+00	73	2395387154859236556	6433988561486492615	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 11:34:03+00	74	2395387154859236556	6433988561486492615	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 11:35:04+00	75	2395387154859236556	6433988561486492615	2026-11-02	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-02 11:36:37+00	76	2395387154859236556	6433988561486492615	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 11:37:13+00	77	2395387154859236556	6433988561486492615	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 14:07:13+00	78	3876334450275449309	9181443865400795222	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 14:07:41+00	79	3876334450275449309	9181443865400795222	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 14:08:55+00	80	3876334450275449309	9181443865400795222	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 14:09:45+00	81	3876334450275449309	9181443865400795222	2026-11-02	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-02 14:09:57+00	82	3876334450275449309	9181443865400795222	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 14:11:07+00	83	3876334450275449309	9181443865400795222	2026-11-02	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-02 14:12:09+00	84	3876334450275449309	9181443865400795222	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 16:27:11+00	85	4665059912737018172	32885400156897773	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 16:28:01+00	86	6935366221027303386	7478268010483692622	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 16:28:22+00	87	4665059912737018172	32885400156897773	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 16:28:29+00	88	4665059912737018172	32885400156897773	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 16:29:21+00	89	6935366221027303386	7478268010483692622	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 16:29:57+00	90	6935366221027303386	7478268010483692622	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 16:48:49+00	91	225884617549774276	8955754771116006738	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 16:49:11+00	92	225884617549774276	8955754771116006738	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 16:50:05+00	93	225884617549774276	8955754771116006738	2026-11-02	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-02 16:51:28+00	94	225884617549774276	8955754771116006738	2026-11-02	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-02 16:52:26+00	95	225884617549774276	8955754771116006738	2026-11-02	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-02 16:53:43+00	96	225884617549774276	8955754771116006738	2026-11-02	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-02 17:09:35+00	97	3193821597600855653	1554809784674426033	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 17:31:50+00	98	2602561812998670729	8920574328244728762	2026-11-02	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-02 17:54:29+00	99	3394490299709833947	6617607376622252302	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 17:55:39+00	100	3394490299709833947	6617607376622252302	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 17:56:58+00	101	3394490299709833947	6617607376622252302	2026-11-02	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-02 17:57:43+00	102	9004496497629427340	1564449151994455753	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 17:58:21+00	103	3394490299709833947	6617607376622252302	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 18:49:55+00	104	6608157650804216971	619966136288009667	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 18:50:42+00	105	6608157650804216971	619966136288009667	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 19:28:07+00	106	6393469401411014047	272649590082326288	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 19:29:05+00	107	6393469401411014047	272649590082326288	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 19:30:27+00	108	6393469401411014047	272649590082326288	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 19:31:03+00	109	6393469401411014047	272649590082326288	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 19:32:00+00	110	6393469401411014047	272649590082326288	2026-11-02	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-02 19:33:28+00	111	6393469401411014047	272649590082326288	2026-11-02	0	\N	demo.test	/panier	Panier	\N
1	2026-11-02 19:48:35+00	112	2176362789241046441	8556293780258197514	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 21:13:08+00	113	6501440391028081776	8589766195335186243	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 21:14:37+00	114	6501440391028081776	8589766195335186243	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-02 21:14:54+00	115	6501440391028081776	8589766195335186243	2026-11-02	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-02 21:16:21+00	116	6501440391028081776	8589766195335186243	2026-11-02	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-02 22:19:28+00	117	9051282970647819296	2599939830743120365	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 22:41:25+00	118	7653192727504520495	4499320003775806948	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 22:42:22+00	119	7653192727504520495	4499320003775806948	2026-11-02	0	\N	demo.test	/contact	Contact	\N
1	2026-11-02 22:52:25+00	120	1150690392866078191	9147680938727049682	2026-11-02	0	\N	demo.test	/	Accueil	\N
1	2026-11-02 22:53:51+00	121	1150690392866078191	9147680938727049682	2026-11-02	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 00:27:41+00	122	1026918941225261246	430348320460603806	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 00:28:56+00	123	1026918941225261246	430348320460603806	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 02:22:21+00	124	9077045288120277327	3993609687691354148	2026-11-03	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-03 02:32:41+00	125	2037731089896396564	4317728727728566508	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 02:33:54+00	126	2037731089896396564	4317728727728566508	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 02:35:00+00	127	2037731089896396564	4317728727728566508	2026-11-03	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-03 02:36:14+00	128	2037731089896396564	4317728727728566508	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 03:15:54+00	129	1282569924475535220	272649590082326288	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 03:17:11+00	130	1282569924475535220	272649590082326288	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 03:17:51+00	131	1282569924475535220	272649590082326288	2026-11-03	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-03 04:22:41+00	132	5090324178535997573	3443399879712673215	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 04:47:44+00	133	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 04:48:14+00	134	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 04:49:20+00	135	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 04:50:30+00	136	568806527516850214	769563469245427037	2026-11-03	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 04:50:36+00	137	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 04:51:41+00	138	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-03 04:52:31+00	139	568806527516850214	769563469245427037	2026-11-03	0	\N	demo.test	/panier	Panier	\N
1	2026-11-03 05:33:57+00	140	3081665049988384340	944968938548314511	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 05:35:22+00	141	3081665049988384340	944968938548314511	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 05:36:38+00	142	3081665049988384340	944968938548314511	2026-11-03	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-03 05:37:53+00	143	3081665049988384340	944968938548314511	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 05:38:28+00	144	3081665049988384340	944968938548314511	2026-11-03	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 05:39:38+00	145	3081665049988384340	944968938548314511	2026-11-03	0	\N	demo.test	/panier	Panier	\N
1	2026-11-03 06:11:49+00	146	7697575525317647187	5739995684171405033	2026-11-03	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-03 06:13:07+00	147	7697575525317647187	5739995684171405033	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 06:13:36+00	148	4365004070453572107	5310691076191627765	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 06:14:02+00	149	4365004070453572107	5310691076191627765	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 06:15:15+00	150	4365004070453572107	5310691076191627765	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 06:15:28+00	151	4365004070453572107	5310691076191627765	2026-11-03	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 06:16:54+00	152	4365004070453572107	5310691076191627765	2026-11-03	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-03 06:17:59+00	153	4365004070453572107	5310691076191627765	2026-11-03	0	\N	demo.test	/panier	Panier	\N
1	2026-11-03 08:08:29+00	154	3278705953105708848	5781434025465844226	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 08:09:31+00	155	3278705953105708848	5781434025465844226	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 08:10:37+00	156	3278705953105708848	5781434025465844226	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 08:12:02+00	157	3278705953105708848	5781434025465844226	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 08:12:52+00	158	3278705953105708848	5781434025465844226	2026-11-03	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-03 08:14:05+00	159	3278705953105708848	5781434025465844226	2026-11-03	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-03 08:53:03+00	160	593936379053956275	2271815510194797771	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 08:54:03+00	161	593936379053956275	2271815510194797771	2026-11-03	0	\N	demo.test	/contact	Contact	\N
1	2026-11-03 10:38:45+00	162	6050944353454960047	475515101093255582	2026-11-03	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-03 10:59:34+00	163	5136162390980604172	3046201519823314662	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 11:48:58+00	164	4481637634544541184	874264577268171393	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 11:49:42+00	165	4481637634544541184	874264577268171393	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 12:16:50+00	166	3041912219471627776	1416325918736055002	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 12:17:14+00	167	3041912219471627776	1416325918736055002	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 12:18:07+00	168	3041912219471627776	1416325918736055002	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 12:19:03+00	169	3041912219471627776	1416325918736055002	2026-11-03	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 12:19:35+00	170	3041912219471627776	1416325918736055002	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 12:20:29+00	171	3041912219471627776	1416325918736055002	2026-11-03	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-03 12:45:30+00	172	6519315127876782182	9127418732810750686	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 12:45:57+00	173	6519315127876782182	9127418732810750686	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 12:47:02+00	174	6519315127876782182	9127418732810750686	2026-11-03	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-03 12:47:24+00	175	6519315127876782182	9127418732810750686	2026-11-03	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-03 12:47:38+00	176	6519315127876782182	9127418732810750686	2026-11-03	0	\N	demo.test	/panier	Panier	\N
1	2026-11-03 17:51:20+00	177	2647733495557062716	7433674388416931509	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 17:52:31+00	178	2647733495557062716	7433674388416931509	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 17:53:50+00	179	2647733495557062716	7433674388416931509	2026-11-03	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-03 17:56:09+00	180	3684979342152695309	9071153702980526497	2026-11-03	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-03 19:23:50+00	181	1511273450002347047	4583241365217357851	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 19:24:00+00	182	1511273450002347047	4583241365217357851	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 20:10:46+00	183	7595413431656694353	6448566140316693315	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 20:12:13+00	184	7595413431656694353	6448566140316693315	2026-11-03	0	\N	demo.test	/contact	Contact	\N
1	2026-11-03 20:43:48+00	185	7865862785550314233	3934541932252439079	2026-11-03	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 20:45:07+00	186	7865862785550314233	3934541932252439079	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 20:46:02+00	187	7865862785550314233	3934541932252439079	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 20:47:30+00	188	7865862785550314233	3934541932252439079	2026-11-03	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 20:48:40+00	189	7865862785550314233	3934541932252439079	2026-11-03	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 20:48:56+00	190	7865862785550314233	3934541932252439079	2026-11-03	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 23:08:09+00	191	5090549918423037234	5712122588817536768	2026-11-04	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-03 23:16:59+00	192	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-03 23:17:13+00	193	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 23:18:03+00	194	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-03 23:18:49+00	195	945746893821969516	1631735652674300326	2026-11-04	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-03 23:19:18+00	196	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 23:20:48+00	197	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-03 23:21:41+00	198	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-03 23:22:08+00	199	945746893821969516	1631735652674300326	2026-11-04	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-03 23:23:20+00	200	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-03 23:23:51+00	201	945746893821969516	1631735652674300326	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-03 23:44:23+00	202	6090021568582058014	7760241663348146595	2026-11-04	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-03 23:44:32+00	203	6090021568582058014	7760241663348146595	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 00:10:13+00	204	1832774106197764767	3504757399658091679	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 00:45:23+00	205	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 00:46:35+00	206	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 00:47:30+00	207	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-04 00:47:56+00	208	3920159922877191293	3647620095731711481	2026-11-04	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-04 00:49:07+00	209	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 00:50:36+00	210	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 00:51:12+00	211	3920159922877191293	3647620095731711481	2026-11-04	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-04 00:52:36+00	212	3920159922877191293	3647620095731711481	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-04 04:50:23+00	213	3807957686535860896	5904447681822814861	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 04:51:49+00	214	3807957686535860896	5904447681822814861	2026-11-04	0	\N	demo.test	/contact	Contact	\N
1	2026-11-04 06:20:16+00	215	6694630757999886609	4392339419699288429	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 06:21:37+00	216	6694630757999886609	4392339419699288429	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 06:22:16+00	217	6694630757999886609	4392339419699288429	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-04 07:29:28+00	218	8924613794185980360	5403081157650809832	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 07:30:19+00	219	8924613794185980360	5403081157650809832	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 07:30:27+00	220	8924613794185980360	5403081157650809832	2026-11-04	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-04 07:30:47+00	221	8924613794185980360	5403081157650809832	2026-11-04	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-04 07:32:06+00	222	8924613794185980360	5403081157650809832	2026-11-04	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-04 07:33:13+00	223	8924613794185980360	5403081157650809832	2026-11-04	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-04 07:34:13+00	224	8924613794185980360	5403081157650809832	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 07:36:00+00	225	3861015417623245534	8176796214437331595	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 07:37:05+00	226	3861015417623245534	8176796214437331595	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 07:38:25+00	227	3861015417623245534	8176796214437331595	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-04 07:39:51+00	228	3861015417623245534	8176796214437331595	2026-11-04	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-04 08:19:30+00	229	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 08:19:35+00	230	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 08:20:37+00	231	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 08:21:16+00	232	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-04 08:22:11+00	233	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-04 08:23:44+00	234	6279647155655353431	4222914137611763220	2026-11-04	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-04 08:24:44+00	235	6279647155655353431	4222914137611763220	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 09:28:08+00	236	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 09:28:45+00	237	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 09:29:34+00	238	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-04 09:29:39+00	239	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 09:31:03+00	240	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 09:31:27+00	241	5737427663766309310	4362513954610602030	2026-11-04	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-04 09:32:23+00	242	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 09:32:53+00	243	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 09:33:20+00	244	5737427663766309310	4362513954610602030	2026-11-04	0	\N	demo.test	/commande	Commande	\N
1	2026-11-04 10:42:09+00	245	2152513578546503491	675211015403910568	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 10:43:13+00	246	2152513578546503491	675211015403910568	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 10:43:50+00	247	2152513578546503491	675211015403910568	2026-11-04	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-04 10:44:24+00	248	6475076660585444198	6558852910483354103	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 10:45:09+00	249	6475076660585444198	6558852910483354103	2026-11-04	0	\N	demo.test	/contact	Contact	\N
1	2026-11-04 10:45:20+00	250	2152513578546503491	675211015403910568	2026-11-04	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-04 12:55:25+00	251	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 12:55:57+00	252	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 12:56:57+00	253	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 12:57:43+00	254	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-04 12:58:57+00	255	2429201223159011249	8920574328244728762	2026-11-04	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-04 12:59:17+00	256	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 13:00:03+00	257	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 13:01:26+00	258	2429201223159011249	8920574328244728762	2026-11-04	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-04 13:02:39+00	259	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 13:03:47+00	260	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/commande	Commande	\N
1	2026-11-04 13:04:25+00	261	2429201223159011249	8920574328244728762	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 14:44:00+00	262	1528863565829626880	7059734013008443024	2026-11-04	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-04 14:44:55+00	263	1528863565829626880	7059734013008443024	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 14:58:27+00	264	6338508145865400675	7089517331173918887	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 15:48:47+00	265	73589809047747262	6617607376622252302	2026-11-04	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-04 15:59:15+00	266	5575629793916988422	5575512371766991689	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 16:00:29+00	267	5575629793916988422	5575512371766991689	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 17:09:04+00	268	5144198916113034456	5093660606404614347	2026-11-04	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-04 17:09:40+00	269	5144198916113034456	5093660606404614347	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 17:28:37+00	270	6750588537470464294	7322317779265340678	2026-11-04	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-04 17:29:45+00	271	6750588537470464294	7322317779265340678	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 17:52:12+00	272	7015706325330698566	1949719674101928967	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 17:52:44+00	273	7015706325330698566	1949719674101928967	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 17:53:53+00	274	7015706325330698566	1949719674101928967	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 19:07:03+00	275	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 19:08:19+00	276	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 19:08:38+00	277	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 19:09:09+00	278	5494741552916883111	3303598877767431640	2026-11-04	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-04 19:10:04+00	279	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 19:10:48+00	280	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-04 19:12:11+00	281	5494741552916883111	3303598877767431640	2026-11-04	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-04 19:13:18+00	282	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 19:14:01+00	283	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 19:14:47+00	284	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/commande	Commande	\N
1	2026-11-04 19:15:07+00	285	5494741552916883111	3303598877767431640	2026-11-04	0	\N	demo.test	/merci	Merci	\N
1	2026-11-04 19:38:48+00	286	1565966802991926360	1805359005233521559	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 19:39:14+00	287	1565966802991926360	1805359005233521559	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 19:39:39+00	288	1565966802991926360	1805359005233521559	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-04 19:47:35+00	289	8255047054019362045	8862911957224855634	2026-11-04	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 19:49:02+00	290	8255047054019362045	8862911957224855634	2026-11-04	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-04 19:50:22+00	291	8255047054019362045	8862911957224855634	2026-11-04	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-04 19:51:26+00	292	8255047054019362045	8862911957224855634	2026-11-04	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-04 19:51:41+00	293	8255047054019362045	8862911957224855634	2026-11-04	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-04 19:52:50+00	294	8255047054019362045	8862911957224855634	2026-11-04	0	\N	demo.test	/panier	Panier	\N
1	2026-11-04 23:12:45+00	295	7281333049479541414	3384422873592274747	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-04 23:48:27+00	296	525843853229620011	7607143505769334205	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:00:06+00	297	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:00:54+00	298	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:01:23+00	299	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:02:20+00	300	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:02:24+00	301	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 01:02:38+00	302	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-05 01:02:42+00	303	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-05 01:03:10+00	304	9103433188878654369	430348320460603806	2026-11-05	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-05 01:03:54+00	305	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-05 01:04:10+00	306	8571599505198054377	5426145472101636679	2026-11-05	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-05 01:04:22+00	307	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:04:41+00	308	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 01:05:21+00	309	9103433188878654369	430348320460603806	2026-11-05	0	\N	demo.test	/panier	Panier	\N
1	2026-11-05 01:05:51+00	310	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/panier	Panier	\N
1	2026-11-05 01:06:55+00	311	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/commande	Commande	\N
1	2026-11-05 01:07:48+00	312	8571599505198054377	5426145472101636679	2026-11-05	0	\N	demo.test	/merci	Merci	\N
1	2026-11-05 01:10:27+00	313	7672332676676253119	9071153702980526497	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:11:07+00	314	7672332676676253119	9071153702980526497	2026-11-05	0	\N	demo.test	/contact	Contact	\N
1	2026-11-05 01:13:36+00	315	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:13:39+00	316	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:14:06+00	317	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:14:29+00	318	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 01:15:13+00	319	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:15:56+00	320	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:16:25+00	321	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 01:16:49+00	322	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-05 01:17:34+00	323	8446941851018527302	3539281571222798933	2026-11-05	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-05 01:17:59+00	324	5611531856213764346	4792259823981107700	2026-11-05	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-05 01:18:09+00	325	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/panier	Panier	\N
1	2026-11-05 01:19:12+00	326	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:19:32+00	327	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/commande	Commande	\N
1	2026-11-05 01:19:49+00	328	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-05 01:20:08+00	329	5611531856213764346	4792259823981107700	2026-11-05	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-05 01:21:00+00	330	8446941851018527302	3539281571222798933	2026-11-05	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 13:37:27+00	395	7537037122255600523	2763291698643986485	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:21:29+00	331	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 01:22:47+00	332	5611531856213764346	4792259823981107700	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:45:23+00	333	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 01:46:23+00	334	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 01:46:47+00	335	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-05 01:47:14+00	336	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-05 01:48:08+00	337	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-05 01:49:14+00	338	1780857751491266003	7329957453326182889	2026-11-05	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-05 01:50:20+00	339	1780857751491266003	7329957453326182889	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 06:44:15+00	340	6570884505847711337	5978332232872696641	2026-11-05	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-05 06:45:14+00	341	6570884505847711337	5978332232872696641	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 07:29:58+00	342	2709017427351122956	6711479026419302901	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 07:30:39+00	343	2709017427351122956	6711479026419302901	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 07:31:03+00	344	2709017427351122956	6711479026419302901	2026-11-05	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-05 07:31:38+00	345	2709017427351122956	6711479026419302901	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 07:31:49+00	346	2709017427351122956	6711479026419302901	2026-11-05	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-05 07:32:30+00	347	2709017427351122956	6711479026419302901	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 07:33:20+00	348	2709017427351122956	6711479026419302901	2026-11-05	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-05 09:31:39+00	349	1244005462738534666	5152563145303958557	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 10:22:17+00	350	3820413679172629017	5727373575343384050	2026-11-05	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-05 10:38:57+00	351	5971622891944645619	7087622133135876516	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 10:39:35+00	352	5971622891944645619	7087622133135876516	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 10:40:39+00	353	5971622891944645619	7087622133135876516	2026-11-05	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 14:05:59+00	354	7180576079942714869	2926606892693508616	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 14:06:13+00	355	7180576079942714869	2926606892693508616	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 15:21:59+00	356	1144708591020037438	5860057776485091088	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 15:23:19+00	357	1144708591020037438	5860057776485091088	2026-11-05	0	\N	demo.test	/contact	Contact	\N
1	2026-11-05 15:43:25+00	358	8836993991338688009	6219216212648400774	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 18:37:49+00	359	2071016035960396399	8097414507755869522	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 18:38:58+00	360	2071016035960396399	8097414507755869522	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 19:11:31+00	361	4731044562365700749	3490593615479554111	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 22:15:45+00	362	8404707508565258496	2871968625874499454	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 22:27:42+00	363	1955506823524708185	7167538608792676684	2026-11-05	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 22:28:47+00	364	1955506823524708185	7167538608792676684	2026-11-05	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 23:13:36+00	365	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-05 23:14:46+00	366	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 23:15:03+00	367	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-05 23:16:33+00	368	4193753167491285615	907451706001963825	2026-11-06	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-05 23:16:53+00	369	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 23:17:36+00	370	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-05 23:18:22+00	371	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-05 23:19:06+00	372	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-05 23:20:00+00	373	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/commande	Commande	\N
1	2026-11-05 23:20:30+00	374	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-05 23:21:06+00	375	4193753167491285615	907451706001963825	2026-11-06	0	\N	demo.test	/merci	Merci	\N
1	2026-11-06 02:25:23+00	376	116239161804307446	2631998970069528562	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 02:25:52+00	377	116239161804307446	2631998970069528562	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 02:26:44+00	378	116239161804307446	2631998970069528562	2026-11-06	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-06 02:27:25+00	379	116239161804307446	2631998970069528562	2026-11-06	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-06 02:27:57+00	380	116239161804307446	2631998970069528562	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 02:28:32+00	381	116239161804307446	2631998970069528562	2026-11-06	0	\N	demo.test	/commande	Commande	\N
1	2026-11-06 06:39:23+00	382	3507296057923889669	8189947292582731277	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 06:40:40+00	383	3507296057923889669	8189947292582731277	2026-11-06	0	\N	demo.test	/contact	Contact	\N
1	2026-11-06 06:46:35+00	384	73966339214344145	344574788120693066	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 09:09:16+00	385	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 09:10:07+00	386	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 09:10:44+00	387	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-06 09:11:40+00	388	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-06 09:12:57+00	389	7304217844373456928	8476941714896189320	2026-11-06	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-06 09:13:44+00	390	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 09:14:07+00	391	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-06 09:15:35+00	392	7304217844373456928	8476941714896189320	2026-11-06	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-06 09:16:52+00	393	7304217844373456928	8476941714896189320	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 13:36:56+00	394	7537037122255600523	2763291698643986485	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 14:07:26+00	396	7926010839859600933	556707204480553811	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 14:16:16+00	397	1120426825839224099	5776292999431836321	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 14:17:33+00	398	1120426825839224099	5776292999431836321	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 14:18:20+00	399	1120426825839224099	5776292999431836321	2026-11-06	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-06 14:18:50+00	400	1120426825839224099	5776292999431836321	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 14:19:35+00	401	1120426825839224099	5776292999431836321	2026-11-06	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-06 14:37:23+00	402	5785622455849804586	755249811276290038	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 14:38:00+00	403	5785622455849804586	755249811276290038	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 14:39:10+00	404	5785622455849804586	755249811276290038	2026-11-06	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-06 14:39:59+00	405	5785622455849804586	755249811276290038	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 14:40:55+00	406	5785622455849804586	755249811276290038	2026-11-06	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-06 15:57:46+00	407	3439223627188069832	6617607376622252302	2026-11-06	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-06 17:06:04+00	408	1600830831263353873	5940250561106383233	2026-11-06	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-06 17:06:26+00	409	1600830831263353873	5940250561106383233	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 19:16:02+00	410	3815921603948983011	9071558421753083795	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 19:17:30+00	411	3815921603948983011	9071558421753083795	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 19:17:35+00	412	3815921603948983011	9071558421753083795	2026-11-06	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-06 19:17:51+00	413	3815921603948983011	9071558421753083795	2026-11-06	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-06 19:18:59+00	414	3815921603948983011	9071558421753083795	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 19:20:00+00	415	3815921603948983011	9071558421753083795	2026-11-06	0	\N	demo.test	/commande	Commande	\N
1	2026-11-06 19:43:51+00	416	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 19:44:22+00	417	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 19:45:16+00	418	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-06 19:46:42+00	419	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 19:47:44+00	420	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-06 19:48:21+00	421	6249245145990517958	5638735133359903355	2026-11-06	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-06 19:49:30+00	422	6249245145990517958	5638735133359903355	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 20:20:19+00	423	7830223684060978680	7161022003241055471	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 20:21:45+00	424	7830223684060978680	7161022003241055471	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 20:23:03+00	425	7830223684060978680	7161022003241055471	2026-11-06	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-06 20:23:19+00	426	7830223684060978680	7161022003241055471	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 20:24:41+00	427	7830223684060978680	7161022003241055471	2026-11-06	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-06 20:46:41+00	428	7569102905176250141	6249500356814652827	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 20:56:32+00	429	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 20:57:36+00	430	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 20:58:26+00	431	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-06 20:59:26+00	432	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-06 20:59:37+00	433	6630860337458551467	3108907299282245606	2026-11-06	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-06 21:00:53+00	434	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/panier	Panier	\N
1	2026-11-06 21:02:13+00	435	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/commande	Commande	\N
1	2026-11-06 21:02:31+00	436	6630860337458551467	3108907299282245606	2026-11-06	0	\N	demo.test	/merci	Merci	\N
1	2026-11-06 21:21:53+00	437	5552962631262375927	4671808903678749481	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 21:22:22+00	438	5552962631262375927	4671808903678749481	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 21:23:02+00	439	5552962631262375927	4671808903678749481	2026-11-06	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-06 21:24:22+00	440	5552962631262375927	4671808903678749481	2026-11-06	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-06 21:25:29+00	441	5552962631262375927	4671808903678749481	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 21:44:35+00	442	3223347628170055567	272649590082326288	2026-11-06	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-06 21:44:52+00	443	6900506434201967312	6115123921643243160	2026-11-06	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 21:46:07+00	444	6900506434201967312	6115123921643243160	2026-11-06	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 23:36:31+00	445	6982090349907867457	6145498903154274096	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-06 23:37:24+00	446	6982090349907867457	6145498903154274096	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-06 23:50:08+00	447	5728132467838471950	4139508766434802785	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-06 23:50:50+00	448	5728132467838471950	4139508766434802785	2026-11-07	0	\N	demo.test	/contact	Contact	\N
1	2026-11-07 00:12:09+00	449	898394365625204621	7099701955583060308	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-07 00:26:19+00	450	4481411614258862264	430348320460603806	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 00:27:45+00	451	4481411614258862264	430348320460603806	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 00:28:37+00	452	4481411614258862264	430348320460603806	2026-11-07	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-07 00:29:16+00	453	4481411614258862264	430348320460603806	2026-11-07	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-07 00:29:33+00	454	4481411614258862264	430348320460603806	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 01:25:17+00	455	3760515932179088157	4715008275400031719	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 01:36:43+00	456	1023563859172707528	9014003460917845088	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 01:37:25+00	457	1023563859172707528	9014003460917845088	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 01:49:08+00	458	5166417452331164953	8920574328244728762	2026-11-07	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-07 01:50:05+00	459	5166417452331164953	8920574328244728762	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 02:50:17+00	460	2407243602670033156	8021324529267653225	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 02:51:24+00	461	2407243602670033156	8021324529267653225	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 02:52:28+00	462	2407243602670033156	8021324529267653225	2026-11-07	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-07 02:57:45+00	463	405809799732346093	4420154011223594016	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 02:58:45+00	464	405809799732346093	4420154011223594016	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 03:00:02+00	465	405809799732346093	4420154011223594016	2026-11-07	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-07 03:46:42+00	466	5404432915286505733	875771957864913855	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 04:24:44+00	467	2996983616152880821	272649590082326288	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 04:57:13+00	468	8925186460930205437	7377393831437900320	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 04:57:25+00	469	8925186460930205437	7377393831437900320	2026-11-07	0	\N	demo.test	/contact	Contact	\N
1	2026-11-07 07:04:54+00	470	3856091736777726925	736979953632089386	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 07:05:48+00	471	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 07:06:09+00	472	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 07:06:20+00	473	3856091736777726925	736979953632089386	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 07:06:54+00	474	3856091736777726925	736979953632089386	2026-11-07	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-07 07:07:13+00	475	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-07 07:08:32+00	476	4425248381018118707	1665221626388910176	2026-11-07	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-07 07:09:12+00	477	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-07 07:09:43+00	478	4425248381018118707	1665221626388910176	2026-11-07	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-07 07:10:19+00	479	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/panier	Panier	\N
1	2026-11-07 07:10:48+00	480	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/commande	Commande	\N
1	2026-11-07 07:11:57+00	481	4425248381018118707	1665221626388910176	2026-11-07	0	\N	demo.test	/merci	Merci	\N
1	2026-11-07 09:53:56+00	482	1727703958636170642	8409604265068808533	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 10:29:01+00	483	247166817369450530	3753509900272272299	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 12:25:53+00	484	5415284422772474795	7280465432574115521	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 12:27:12+00	485	5415284422772474795	7280465432574115521	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 12:27:31+00	486	5415284422772474795	7280465432574115521	2026-11-07	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-07 12:28:46+00	487	5415284422772474795	7280465432574115521	2026-11-07	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-07 12:29:23+00	488	5415284422772474795	7280465432574115521	2026-11-07	0	\N	demo.test	/panier	Panier	\N
1	2026-11-07 13:24:58+00	489	5494943688755319849	7004792183789986984	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 13:27:19+00	490	4545971092398866863	6440309848465728115	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 13:28:04+00	491	4545971092398866863	6440309848465728115	2026-11-07	0	\N	demo.test	/contact	Contact	\N
1	2026-11-07 14:16:22+00	492	7118036245158541218	6360955516275488896	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 14:17:10+00	493	7118036245158541218	6360955516275488896	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 15:04:22+00	494	7232406325103972311	7512381313375367570	2026-11-07	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-07 15:05:56+00	495	7232406325103972311	7512381313375367570	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 16:31:29+00	496	5648159651832726324	9071153702980526497	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-07 16:32:20+00	497	5648159651832726324	9071153702980526497	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 16:53:25+00	498	3236057563687047294	4997452763374730022	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 16:54:40+00	499	3236057563687047294	4997452763374730022	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 16:54:59+00	500	3236057563687047294	4997452763374730022	2026-11-07	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-07 16:55:42+00	501	3236057563687047294	4997452763374730022	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 17:21:49+00	502	3081073079750538842	5967625074847668153	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-07 17:23:17+00	503	3081073079750538842	5967625074847668153	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 17:30:57+00	504	5204487011888622578	1113650107330992043	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-07 17:31:56+00	505	5204487011888622578	1113650107330992043	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 17:34:00+00	506	3519625167884230632	820289167234158520	2026-11-07	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-07 17:56:09+00	507	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 17:56:39+00	508	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 17:57:01+00	509	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-07 17:57:21+00	510	1818398421990049768	5187082757521342162	2026-11-07	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-07 17:57:53+00	511	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 17:58:59+00	512	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/panier	Panier	\N
1	2026-11-07 17:59:19+00	513	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/commande	Commande	\N
1	2026-11-07 18:00:17+00	514	1818398421990049768	5187082757521342162	2026-11-07	0	\N	demo.test	/merci	Merci	\N
1	2026-11-07 19:26:45+00	515	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 19:28:15+00	516	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 19:28:35+00	517	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-07 19:28:46+00	518	7973850293573043755	5594006346020053534	2026-11-07	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-07 19:30:07+00	519	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-07 19:30:36+00	520	7973850293573043755	5594006346020053534	2026-11-07	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-07 19:30:42+00	521	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/panier	Panier	\N
1	2026-11-07 19:31:31+00	522	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/commande	Commande	\N
1	2026-11-07 19:32:57+00	523	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/panier	Panier	\N
1	2026-11-07 19:33:21+00	524	7973850293573043755	5594006346020053534	2026-11-07	0	\N	demo.test	/merci	Merci	\N
1	2026-11-07 21:59:27+00	525	1197982306524009776	980321007183617402	2026-11-07	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-07 22:00:56+00	526	1197982306524009776	980321007183617402	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 22:49:56+00	527	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/	Accueil	\N
1	2026-11-07 22:50:19+00	528	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 22:50:36+00	529	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-07 22:51:55+00	530	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-07 22:52:42+00	531	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-07 22:53:52+00	532	7406607408537456723	4828275967978392023	2026-11-07	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-07 22:54:22+00	533	7406607408537456723	4828275967978392023	2026-11-07	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-08 02:01:45+00	534	5450801762539700521	4310203253451917002	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 02:02:57+00	535	5450801762539700521	4310203253451917002	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 02:03:12+00	536	5450801762539700521	4310203253451917002	2026-11-08	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-08 02:03:43+00	537	5450801762539700521	4310203253451917002	2026-11-08	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-08 02:04:37+00	538	5450801762539700521	4310203253451917002	2026-11-08	0	\N	demo.test	/panier	Panier	\N
1	2026-11-08 02:27:57+00	539	3565605270550501511	6874052263670996173	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 02:28:11+00	540	3565605270550501511	6874052263670996173	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 02:36:39+00	541	1259082364238251555	6617607376622252302	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 02:37:01+00	542	1259082364238251555	6617607376622252302	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 02:37:15+00	543	1259082364238251555	6617607376622252302	2026-11-08	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-08 02:41:00+00	544	6381892751683339870	2018245003364941182	2026-11-08	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-08 03:00:42+00	545	9062130183025193201	5002469135842148894	2026-11-08	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-08 03:19:57+00	546	2614735612760488033	6377640877735230039	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 03:20:03+00	547	2614735612760488033	6377640877735230039	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 03:20:11+00	548	2614735612760488033	6377640877735230039	2026-11-08	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-08 03:21:17+00	549	2614735612760488033	6377640877735230039	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 03:49:02+00	550	3781557479236243478	5771075740409586184	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 04:21:56+00	551	8478573346722084844	430348320460603806	2026-11-08	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-08 04:26:06+00	552	5932616746367792953	7726879377662122185	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 04:26:59+00	553	5932616746367792953	7726879377662122185	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 04:27:22+00	554	5932616746367792953	7726879377662122185	2026-11-08	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-08 04:27:48+00	555	5932616746367792953	7726879377662122185	2026-11-08	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-08 04:28:38+00	556	5932616746367792953	7726879377662122185	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 05:30:38+00	557	1219334033641406793	3729555453535939848	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 05:30:55+00	558	1219334033641406793	3729555453535939848	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 06:02:41+00	559	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 06:03:27+00	560	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 06:03:59+00	561	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-08 06:05:10+00	562	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-08 06:05:45+00	563	4844930174014069812	4385916997930633343	2026-11-08	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-08 06:05:52+00	564	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 06:06:17+00	565	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/panier	Panier	\N
1	2026-11-08 06:07:16+00	566	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/commande	Commande	\N
1	2026-11-08 06:07:58+00	567	4844930174014069812	4385916997930633343	2026-11-08	0	\N	demo.test	/merci	Merci	\N
1	2026-11-08 07:12:32+00	568	827637341295405139	6671139780141621901	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 07:13:19+00	569	827637341295405139	6671139780141621901	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 07:22:40+00	570	2880606507794504069	3239625493728715271	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 08:23:43+00	571	7035472512789475761	5863459216685742474	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 10:17:01+00	572	7529077704313916107	1396279255933794608	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 10:18:26+00	573	7529077704313916107	1396279255933794608	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 10:19:10+00	574	7529077704313916107	1396279255933794608	2026-11-08	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-08 10:19:21+00	575	7529077704313916107	1396279255933794608	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 11:12:57+00	576	4572752029432572476	3671514391007788878	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 11:13:45+00	577	4572752029432572476	3671514391007788878	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 11:14:00+00	578	4572752029432572476	3671514391007788878	2026-11-08	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-08 11:14:15+00	579	4572752029432572476	3671514391007788878	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 13:22:12+00	580	8607017915315736925	2970939608342846227	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 13:30:20+00	581	2319938160585648492	5161505179405707506	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 13:41:43+00	582	3235813386697672027	4894064554960773653	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 13:42:31+00	583	3235813386697672027	4894064554960773653	2026-11-08	0	\N	demo.test	/contact	Contact	\N
1	2026-11-08 14:37:12+00	584	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 14:37:23+00	585	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 14:38:52+00	586	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-08 14:39:45+00	587	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-08 14:41:00+00	588	3082754132762187961	7998436537175895147	2026-11-08	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-08 14:41:44+00	589	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 14:41:50+00	590	3082754132762187961	7998436537175895147	2026-11-08	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-08 14:50:03+00	591	1578045536825895833	3082785758577967875	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 14:51:14+00	592	1578045536825895833	3082785758577967875	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 14:52:32+00	593	7908783784812673967	2363300606033772549	2026-11-08	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-08 14:52:49+00	594	7908783784812673967	2363300606033772549	2026-11-08	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 15:44:34+00	595	2355412065889680340	7087553825128214868	2026-11-08	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-08 17:01:19+00	596	2868692002192806026	5049654562156433877	2026-11-08	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-08 18:22:18+00	597	1375893913759914512	1548331920268562583	2026-11-08	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-08 19:16:18+00	598	6312422095635361298	311335503211501883	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 20:21:47+00	599	4934705711898564262	8617635914220938441	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 22:26:15+00	600	4500174072648060371	8920574328244728762	2026-11-08	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-08 22:47:02+00	601	4486998635230015624	4044588919407893665	2026-11-08	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 23:36:04+00	602	6755960180168240818	6835917409752323785	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-08 23:36:21+00	603	6755960180168240818	6835917409752323785	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-08 23:59:04+00	604	2138137700410452156	3527319940179415829	2026-11-09	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-09 03:14:14+00	605	6775362292625319169	9071153702980526497	2026-11-09	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-09 03:47:38+00	606	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 03:48:13+00	607	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 03:49:05+00	608	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-09 03:49:16+00	609	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 03:50:27+00	610	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-09 03:51:26+00	611	286388217529087622	272649590082326288	2026-11-09	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-09 03:51:42+00	612	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 03:52:25+00	613	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-09 03:53:24+00	614	286388217529087622	272649590082326288	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 05:24:39+00	615	5564805187655531239	7972066723342110590	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 05:25:26+00	616	5564805187655531239	7972066723342110590	2026-11-09	0	\N	demo.test	/contact	Contact	\N
1	2026-11-09 06:45:38+00	617	1395829590370048411	2057174506364577923	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 08:32:09+00	618	8704825911188709288	3226276464858525662	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 08:33:16+00	619	8704825911188709288	3226276464858525662	2026-11-09	0	\N	demo.test	/contact	Contact	\N
1	2026-11-09 09:12:55+00	620	2226088304824795008	1489342364576618434	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 09:13:00+00	621	2226088304824795008	1489342364576618434	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 09:13:47+00	622	2226088304824795008	1489342364576618434	2026-11-09	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-09 09:14:08+00	623	2226088304824795008	1489342364576618434	2026-11-09	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-09 09:14:44+00	624	2226088304824795008	1489342364576618434	2026-11-09	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-09 09:15:36+00	625	2226088304824795008	1489342364576618434	2026-11-09	0	\N	demo.test	/panier	Panier	\N
1	2026-11-09 10:55:02+00	626	3986187610890530971	3451842557558153931	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 10:56:21+00	627	5457657444435494720	8306785244919332893	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 10:56:34+00	628	3986187610890530971	3451842557558153931	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 15:46:31+00	629	943105894600298452	7783067643521180217	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 17:39:17+00	630	3929987457061519985	2178301155999089007	2026-11-09	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-09 18:08:31+00	631	5421798589644048121	2838142685700502428	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 18:08:50+00	632	5421798589644048121	2838142685700502428	2026-11-09	0	\N	demo.test	/contact	Contact	\N
1	2026-11-09 18:44:41+00	633	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 18:45:27+00	634	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 18:45:42+00	635	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-09 18:46:23+00	636	7305135098423425253	4228482610569945893	2026-11-09	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-09 18:47:32+00	637	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-09 18:48:18+00	638	7305135098423425253	4228482610569945893	2026-11-09	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-09 18:48:40+00	639	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 18:49:10+00	640	7305135098423425253	4228482610569945893	2026-11-09	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-09 19:49:41+00	641	7307318835819547240	3868611321456406515	2026-11-09	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-09 19:51:13+00	642	7307318835819547240	3868611321456406515	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 20:06:20+00	643	1708218251006955265	7267209825261954548	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 20:07:49+00	644	1708218251006955265	7267209825261954548	2026-11-09	0	\N	demo.test	/contact	Contact	\N
1	2026-11-09 20:34:00+00	645	6837590951493314479	5303941011377334028	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 20:35:30+00	646	6837590951493314479	5303941011377334028	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 20:36:54+00	647	6837590951493314479	5303941011377334028	2026-11-09	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-09 20:37:25+00	648	6837590951493314479	5303941011377334028	2026-11-09	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-09 20:38:31+00	649	6837590951493314479	5303941011377334028	2026-11-09	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-09 20:38:50+00	650	6837590951493314479	5303941011377334028	2026-11-09	0	\N	demo.test	/panier	Panier	\N
1	2026-11-09 20:58:08+00	651	1475583738644810690	9117831953310858381	2026-11-09	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 20:58:49+00	652	1475583738644810690	9117831953310858381	2026-11-09	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-09 20:59:08+00	653	1475583738644810690	9117831953310858381	2026-11-09	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-09 20:59:40+00	654	1475583738644810690	9117831953310858381	2026-11-09	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-10 23:29:14+00	719	9207479710352144292	2119457860242433479	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 21:00:29+00	655	1475583738644810690	9117831953310858381	2026-11-09	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-09 21:00:44+00	656	1475583738644810690	9117831953310858381	2026-11-09	0	\N	demo.test	/panier	Panier	\N
1	2026-11-09 23:07:29+00	657	860090246069210647	2384282295444640730	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 23:41:19+00	658	4795977260373679006	5735183923532709303	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-09 23:41:58+00	659	4795977260373679006	5735183923532709303	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 00:35:45+00	660	3094567347924462185	5289300090387675810	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 01:48:21+00	661	7069909619453819701	7502873513696588771	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 03:12:57+00	662	1463235116771291614	6564913644927433603	2026-11-10	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-10 05:08:03+00	663	6192530879179337482	904484822332529336	2026-11-10	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-10 05:09:23+00	664	6192530879179337482	904484822332529336	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 06:32:09+00	665	10263395122326026	3867350930728411718	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 06:33:13+00	666	10263395122326026	3867350930728411718	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 06:34:45+00	667	10263395122326026	3867350930728411718	2026-11-10	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-10 06:35:56+00	668	10263395122326026	3867350930728411718	2026-11-10	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-10 06:37:17+00	669	10263395122326026	3867350930728411718	2026-11-10	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-10 09:11:20+00	670	5358594898691811354	5676349009200025160	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 09:54:31+00	671	5379601394469025345	7252531601270741461	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 11:22:17+00	672	5873344156774057233	1914405426303545471	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 11:23:26+00	673	1399155879283281675	8933587624478359050	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 11:23:57+00	674	1399155879283281675	8933587624478359050	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 11:24:44+00	675	1399155879283281675	8933587624478359050	2026-11-10	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-10 12:27:01+00	676	9073223219625225859	4248030747521328574	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 12:27:12+00	677	9073223219625225859	4248030747521328574	2026-11-10	0	\N	demo.test	/contact	Contact	\N
1	2026-11-10 12:44:06+00	678	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 12:44:51+00	679	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 12:45:19+00	680	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-10 12:46:36+00	681	4410433730117554813	7023584167428502611	2026-11-10	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-10 12:47:29+00	682	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-10 12:48:04+00	683	4410433730117554813	7023584167428502611	2026-11-10	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-10 12:48:19+00	684	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-10 12:49:29+00	685	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 12:49:39+00	686	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/panier	Panier	\N
1	2026-11-10 12:50:53+00	687	4410433730117554813	7023584167428502611	2026-11-10	0	\N	demo.test	/commande	Commande	\N
1	2026-11-10 13:29:09+00	688	2358981139668855550	1326422008395539103	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 13:30:31+00	689	2358981139668855550	1326422008395539103	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 13:31:39+00	690	2358981139668855550	1326422008395539103	2026-11-10	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-10 13:32:23+00	691	2358981139668855550	1326422008395539103	2026-11-10	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-10 13:33:52+00	692	2358981139668855550	1326422008395539103	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 13:34:03+00	693	2358981139668855550	1326422008395539103	2026-11-10	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-10 14:30:56+00	694	4310811923838580993	6617607376622252302	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 14:31:03+00	695	4310811923838580993	6617607376622252302	2026-11-10	0	\N	demo.test	/contact	Contact	\N
1	2026-11-10 14:59:13+00	696	580390367646225224	237542763728686724	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 16:39:58+00	697	8665934454175333067	7671342411451618546	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 16:41:32+00	698	8665934454175333067	7671342411451618546	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 16:42:21+00	699	8665934454175333067	7671342411451618546	2026-11-10	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-10 16:43:04+00	700	8665934454175333067	7671342411451618546	2026-11-10	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-10 17:16:23+00	701	1009208471723572932	8920574328244728762	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 17:49:30+00	702	3990879116703391780	7529323215108511032	2026-11-10	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-10 17:49:58+00	703	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 17:50:39+00	704	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 17:51:37+00	705	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-10 17:51:58+00	706	3264709089589885318	8185567793226048188	2026-11-10	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-10 17:53:01+00	707	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-10 17:54:05+00	708	3264709089589885318	8185567793226048188	2026-11-10	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-10 17:54:22+00	709	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/panier	Panier	\N
1	2026-11-10 17:54:47+00	710	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/commande	Commande	\N
1	2026-11-10 17:54:59+00	711	3264709089589885318	8185567793226048188	2026-11-10	0	\N	demo.test	/merci	Merci	\N
1	2026-11-10 18:32:13+00	712	306598545949221166	1098981029283127500	2026-11-10	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-10 18:33:44+00	713	306598545949221166	1098981029283127500	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 18:41:20+00	714	1838860039426144785	2703482789246087932	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 18:42:26+00	715	1838860039426144785	2703482789246087932	2026-11-10	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 20:55:18+00	716	5493313928186760684	8949659452042000289	2026-11-10	0	\N	demo.test	/	Accueil	\N
1	2026-11-10 23:23:47+00	717	7811745216458855043	3304693341248349842	2026-11-11	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-10 23:24:28+00	718	7811745216458855043	3304693341248349842	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 23:30:12+00	720	9207479710352144292	2119457860242433479	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 23:31:38+00	721	9207479710352144292	2119457860242433479	2026-11-11	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-10 23:32:46+00	722	9207479710352144292	2119457860242433479	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-10 23:33:32+00	723	9207479710352144292	2119457860242433479	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 00:01:19+00	724	6035985435853115130	430348320460603806	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 00:02:03+00	725	6035985435853115130	430348320460603806	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 00:02:21+00	726	6035985435853115130	430348320460603806	2026-11-11	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-11 00:03:54+00	727	6035985435853115130	430348320460603806	2026-11-11	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-11 01:32:53+00	728	4069639328693954504	5791586709723804404	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 01:33:41+00	729	4069639328693954504	5791586709723804404	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 02:21:18+00	730	8729481751498945122	6617607376622252302	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 02:31:33+00	731	8455626678335219627	7649944947005403275	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 02:32:11+00	732	8455626678335219627	7649944947005403275	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 02:33:37+00	733	8455626678335219627	7649944947005403275	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 02:34:39+00	734	8455626678335219627	7649944947005403275	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 02:34:39+00	735	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 02:34:46+00	736	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 02:35:21+00	737	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-11 02:36:42+00	738	5404872676561384175	2569465412428518600	2026-11-11	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-11 02:38:11+00	739	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 02:38:17+00	740	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 02:38:39+00	741	5404872676561384175	2569465412428518600	2026-11-11	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-11 02:40:01+00	742	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-11 02:40:53+00	743	5404872676561384175	2569465412428518600	2026-11-11	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-11 02:40:59+00	744	5404872676561384175	2569465412428518600	2026-11-11	0	\N	demo.test	/panier	Panier	\N
1	2026-11-11 04:06:10+00	745	5225384948468371532	2202016184670128785	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 04:07:20+00	746	5225384948468371532	2202016184670128785	2026-11-11	0	\N	demo.test	/contact	Contact	\N
1	2026-11-11 05:56:46+00	747	3365111323268650885	8672066002432765524	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 05:57:22+00	748	3365111323268650885	8672066002432765524	2026-11-11	0	\N	demo.test	/contact	Contact	\N
1	2026-11-11 07:01:43+00	749	3051243599605247436	8121524319529930110	2026-11-11	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-11 07:05:51+00	750	645310303949460008	4458853036651509379	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 07:07:10+00	751	3221727009514877282	7076311118382508680	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 07:07:21+00	752	3221727009514877282	7076311118382508680	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 07:08:05+00	753	3221727009514877282	7076311118382508680	2026-11-11	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-11 07:09:24+00	754	3221727009514877282	7076311118382508680	2026-11-11	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-11 07:10:57+00	755	3221727009514877282	7076311118382508680	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 07:35:47+00	756	3388986882557540515	1840108621155943092	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 07:36:59+00	757	3388986882557540515	1840108621155943092	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 07:57:45+00	758	5727953362046137315	1633180703795194400	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 07:58:04+00	759	5727953362046137315	1633180703795194400	2026-11-11	0	\N	demo.test	/contact	Contact	\N
1	2026-11-11 08:49:50+00	760	1363954270831233929	754650463400530214	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 08:50:17+00	761	1363954270831233929	754650463400530214	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 08:51:42+00	762	1363954270831233929	754650463400530214	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 08:53:16+00	763	1363954270831233929	754650463400530214	2026-11-11	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-11 08:53:39+00	764	1363954270831233929	754650463400530214	2026-11-11	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-11 09:02:43+00	765	3752255343479590114	8787281280731524780	2026-11-11	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-11 09:04:17+00	766	3752255343479590114	8787281280731524780	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 09:13:51+00	767	9029319376204823392	8486596106260578687	2026-11-11	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-11 09:13:58+00	768	9029319376204823392	8486596106260578687	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 10:17:12+00	769	4985875355601253741	818020615124319724	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 10:17:28+00	770	4985875355601253741	818020615124319724	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 10:18:45+00	771	4985875355601253741	818020615124319724	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 10:19:49+00	772	4985875355601253741	818020615124319724	2026-11-11	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-11 10:20:49+00	773	4985875355601253741	818020615124319724	2026-11-11	0	\N	demo.test	/panier	Panier	\N
1	2026-11-11 10:21:16+00	774	4985875355601253741	818020615124319724	2026-11-11	0	\N	demo.test	/commande	Commande	\N
1	2026-11-11 10:50:29+00	775	4613083031622727933	64530228092651856	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 10:50:48+00	776	4613083031622727933	64530228092651856	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 10:52:06+00	777	4613083031622727933	64530228092651856	2026-11-11	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-11 12:51:09+00	778	2441203152994564132	464344498112914721	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 12:51:14+00	779	2441203152994564132	464344498112914721	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 13:21:30+00	780	6870233028578555990	1495857736300042436	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 13:56:07+00	781	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 13:57:12+00	782	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 13:57:55+00	783	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-11 13:58:18+00	784	3448508138820334316	9071153702980526497	2026-11-11	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-11 13:59:46+00	785	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-11 14:01:00+00	786	3448508138820334316	9071153702980526497	2026-11-11	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-11 14:02:19+00	787	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/panier	Panier	\N
1	2026-11-11 14:02:30+00	788	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/commande	Commande	\N
1	2026-11-11 14:03:36+00	789	3448508138820334316	9071153702980526497	2026-11-11	0	\N	demo.test	/merci	Merci	\N
1	2026-11-11 15:06:46+00	790	5954179033245703017	2196229523881850616	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 15:07:59+00	791	5954179033245703017	2196229523881850616	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 16:46:58+00	792	1235682132818778620	7806117183919941080	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 17:34:03+00	793	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 17:35:20+00	794	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 17:35:52+00	795	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-11 17:36:48+00	796	3714711319810742235	6132814662097247468	2026-11-11	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-11 17:37:50+00	797	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 17:37:56+00	798	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/panier	Panier	\N
1	2026-11-11 17:39:10+00	799	3714711319810742235	6132814662097247468	2026-11-11	0	\N	demo.test	/commande	Commande	\N
1	2026-11-11 17:58:00+00	800	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 17:58:33+00	801	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 18:00:05+00	802	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-11 18:01:33+00	803	2074841397929330978	1036925860096460240	2026-11-11	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-11 18:01:43+00	804	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-11 18:02:00+00	805	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 18:02:37+00	806	2074841397929330978	1036925860096460240	2026-11-11	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 18:41:28+00	807	5452755877345712606	7013691329903819060	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 18:41:58+00	808	1677216482836180872	7865048943001818836	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 18:42:19+00	809	5452755877345712606	7013691329903819060	2026-11-11	0	\N	demo.test	/contact	Contact	\N
1	2026-11-11 18:42:50+00	810	1677216482836180872	7865048943001818836	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 18:43:40+00	811	1677216482836180872	7865048943001818836	2026-11-11	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-11 18:45:03+00	812	1677216482836180872	7865048943001818836	2026-11-11	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-11 18:46:37+00	813	1677216482836180872	7865048943001818836	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 18:57:22+00	814	6180926880797916743	4012755097344772443	2026-11-11	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-11 20:32:51+00	815	298268154616076535	1944963170367932791	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 20:34:11+00	816	298268154616076535	1944963170367932791	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 20:51:00+00	817	694080416242406202	4217232372495062293	2026-11-11	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 20:52:29+00	818	694080416242406202	4217232372495062293	2026-11-11	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 23:03:35+00	819	8350974527020570917	9005293118352752661	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 23:04:30+00	820	8350974527020570917	9005293118352752661	2026-11-12	0	\N	demo.test	/contact	Contact	\N
1	2026-11-11 23:41:20+00	821	871014808120265860	2084415447107813653	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 23:42:50+00	822	871014808120265860	2084415447107813653	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 23:48:58+00	823	6957735605572976278	272649590082326288	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-11 23:49:33+00	824	6957735605572976278	272649590082326288	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-11 23:50:03+00	825	6957735605572976278	272649590082326288	2026-11-12	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-11 23:51:12+00	826	6957735605572976278	272649590082326288	2026-11-12	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-12 00:57:12+00	827	4664522126772686330	1477410179367143103	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 00:57:35+00	828	4664522126772686330	1477410179367143103	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 00:58:44+00	829	4664522126772686330	1477410179367143103	2026-11-12	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-12 00:59:56+00	830	4664522126772686330	1477410179367143103	2026-11-12	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-12 01:00:57+00	831	4664522126772686330	1477410179367143103	2026-11-12	0	\N	demo.test	/panier	Panier	\N
1	2026-11-12 01:01:41+00	832	4664522126772686330	1477410179367143103	2026-11-12	0	\N	demo.test	/commande	Commande	\N
1	2026-11-12 01:36:41+00	833	5536143822190507400	2330944443900264582	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 01:51:15+00	834	9055863148218601080	469936003754544987	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 01:51:43+00	835	9055863148218601080	469936003754544987	2026-11-12	0	\N	demo.test	/contact	Contact	\N
1	2026-11-12 03:09:13+00	836	2301534751827791851	1218801492294251717	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 03:50:48+00	837	3043286308236470473	8920574328244728762	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 03:51:58+00	838	3043286308236470473	8920574328244728762	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 03:52:42+00	839	1982022744915150305	7842605789639273603	2026-11-12	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-12 03:56:33+00	840	8915972379981596633	8715283706086687470	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 03:57:10+00	841	8915972379981596633	8715283706086687470	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 04:45:06+00	842	7729654558344888057	3422495458930422156	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 04:45:46+00	843	7729654558344888057	3422495458930422156	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 04:46:12+00	844	7729654558344888057	3422495458930422156	2026-11-12	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-12 04:46:55+00	845	7729654558344888057	3422495458930422156	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 04:48:10+00	846	7729654558344888057	3422495458930422156	2026-11-12	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-12 04:49:40+00	847	7729654558344888057	3422495458930422156	2026-11-12	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-12 04:50:48+00	848	7729654558344888057	3422495458930422156	2026-11-12	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-12 05:18:55+00	849	5801369539681144084	8585693391852064527	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 05:20:25+00	850	605027239274154457	6516661177528617715	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 07:38:38+00	851	8000130175876635917	4562924329045792901	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 08:08:01+00	852	8268061409428097410	3748003198426487123	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 08:09:35+00	853	8268061409428097410	3748003198426487123	2026-11-12	0	\N	demo.test	/contact	Contact	\N
1	2026-11-12 09:05:33+00	854	8336844627123450408	763812638882191333	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 09:06:04+00	855	8336844627123450408	763812638882191333	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 09:08:46+00	856	9062457871466690627	1506832234720800414	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 09:38:29+00	857	4221005550201839176	8415213359651103438	2026-11-12	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-12 10:28:50+00	858	1329999432105092234	8793559086481689952	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 10:29:46+00	859	1329999432105092234	8793559086481689952	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 10:30:31+00	860	1329999432105092234	8793559086481689952	2026-11-12	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-12 10:44:18+00	861	2248802293730507904	3949314069032377751	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 10:44:38+00	862	2248802293730507904	3949314069032377751	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 10:45:58+00	863	2248802293730507904	3949314069032377751	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 10:46:35+00	864	2248802293730507904	3949314069032377751	2026-11-12	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-12 10:56:25+00	865	8728136406545454623	6276154092434177420	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 10:57:50+00	866	8728136406545454623	6276154092434177420	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 10:57:59+00	867	8728136406545454623	6276154092434177420	2026-11-12	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-12 10:58:46+00	868	8728136406545454623	6276154092434177420	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 12:34:01+00	869	3664169072904597795	6054714594425443625	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 12:34:13+00	870	3664169072904597795	6054714594425443625	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 12:35:04+00	871	3664169072904597795	6054714594425443625	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 12:35:12+00	872	3664169072904597795	6054714594425443625	2026-11-12	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-12 12:36:36+00	873	3664169072904597795	6054714594425443625	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 12:57:49+00	874	2412490032325231153	4637917552588325495	2026-11-12	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-12 12:58:07+00	875	2412490032325231153	4637917552588325495	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 13:48:21+00	876	5680812265241801555	5193594794956265268	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 13:48:32+00	877	5680812265241801555	5193594794956265268	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 13:48:47+00	878	5680812265241801555	5193594794956265268	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 13:50:02+00	879	5680812265241801555	5193594794956265268	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 17:24:29+00	880	6247009163130884152	5262607163706349623	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 17:24:41+00	881	6247009163130884152	5262607163706349623	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 17:25:23+00	882	6247009163130884152	5262607163706349623	2026-11-12	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-12 17:25:58+00	883	6247009163130884152	5262607163706349623	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 17:35:52+00	884	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 17:37:24+00	885	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-12 17:38:46+00	886	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-12 17:39:36+00	887	2813077524382553364	8114896952653450791	2026-11-12	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-12 17:40:53+00	888	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/panier	Panier	\N
1	2026-11-12 17:42:24+00	889	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/commande	Commande	\N
1	2026-11-12 17:43:12+00	890	2813077524382553364	8114896952653450791	2026-11-12	0	\N	demo.test	/merci	Merci	\N
1	2026-11-12 21:16:10+00	891	841022638105595972	8175023649091372210	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 21:23:50+00	892	8990924637989030346	9071153702980526497	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 22:18:36+00	893	6887927194132189276	6354090812372468456	2026-11-12	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-12 22:23:14+00	894	6078653584318431897	430348320460603806	2026-11-12	0	\N	demo.test	/	Accueil	\N
1	2026-11-12 23:10:20+00	895	7167316460674927287	8286747764446364094	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 01:14:00+00	896	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 01:14:28+00	897	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 01:14:57+00	898	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 01:16:21+00	899	5042920931810672805	3789354265522306358	2026-11-13	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-13 01:17:01+00	900	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 01:18:10+00	901	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 01:18:38+00	902	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/commande	Commande	\N
1	2026-11-13 01:19:03+00	903	5042920931810672805	3789354265522306358	2026-11-13	0	\N	demo.test	/merci	Merci	\N
1	2026-11-13 03:43:50+00	904	8612368479229952611	272649590082326288	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 04:26:21+00	905	8843500116692689741	985490329257708367	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 04:27:34+00	906	8843500116692689741	985490329257708367	2026-11-13	0	\N	demo.test	/contact	Contact	\N
1	2026-11-13 05:22:15+00	907	2578956798542006203	8920574328244728762	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 05:23:36+00	908	2578956798542006203	8920574328244728762	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 05:25:00+00	909	2578956798542006203	8920574328244728762	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 05:25:07+00	910	2578956798542006203	8920574328244728762	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 05:26:18+00	911	2578956798542006203	8920574328244728762	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 05:26:35+00	912	2578956798542006203	8920574328244728762	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 05:49:27+00	913	5112967193414895671	7839596042950956679	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 05:50:48+00	914	5112967193414895671	7839596042950956679	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 05:51:29+00	915	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 05:51:59+00	916	5112967193414895671	7839596042950956679	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 05:52:25+00	917	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 05:53:19+00	918	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 05:53:29+00	919	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-13 05:53:35+00	920	121328707729037193	8572223065112819827	2026-11-13	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-13 05:54:58+00	921	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 05:56:07+00	922	121328707729037193	8572223065112819827	2026-11-13	0	\N	demo.test	/commande	Commande	\N
1	2026-11-13 07:53:49+00	923	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 07:54:07+00	924	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 07:54:54+00	925	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-13 07:55:01+00	926	6024544966716445148	2553018262663754236	2026-11-13	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-13 07:55:56+00	927	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 07:57:15+00	928	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-13 07:57:48+00	929	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 07:59:01+00	930	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 07:59:54+00	931	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 08:01:11+00	932	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/commande	Commande	\N
1	2026-11-13 08:01:17+00	933	6024544966716445148	2553018262663754236	2026-11-13	0	\N	demo.test	/merci	Merci	\N
1	2026-11-13 08:21:25+00	934	7877937595405269086	7460140622357074531	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 08:22:05+00	935	7877937595405269086	7460140622357074531	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 08:53:23+00	936	5356426917978329765	6807992960833952510	2026-11-13	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-13 08:54:39+00	937	5356426917978329765	6807992960833952510	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 09:14:06+00	938	2718984433185476230	8815927075081540194	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 09:14:33+00	939	2718984433185476230	8815927075081540194	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 09:14:45+00	940	2718984433185476230	8815927075081540194	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 09:15:51+00	941	2718984433185476230	8815927075081540194	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 09:16:23+00	942	2718984433185476230	8815927075081540194	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 12:28:33+00	943	7791188913823838414	3968477676274218301	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 15:32:56+00	944	3985287512459099486	159103229786885133	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 15:34:01+00	945	3985287512459099486	159103229786885133	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:16:20+00	946	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 16:17:47+00	947	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:18:05+00	948	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 16:19:06+00	949	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:20:29+00	950	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 16:21:31+00	951	3670150771350316579	22754855929551633	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 16:21:58+00	952	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 16:22:26+00	953	3670150771350316579	22754855929551633	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:23:19+00	954	3670150771350316579	22754855929551633	2026-11-13	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-13 16:23:31+00	955	7414930576803411283	6617607376622252302	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 16:23:37+00	956	7414930576803411283	6617607376622252302	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 16:24:42+00	957	3670150771350316579	22754855929551633	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:57:38+00	958	4418401468820930489	6372079417921901198	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 16:58:25+00	959	4418401468820930489	6372079417921901198	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 16:59:25+00	960	4418401468820930489	6372079417921901198	2026-11-13	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-13 16:59:54+00	961	4418401468820930489	6372079417921901198	2026-11-13	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-13 17:00:43+00	962	4418401468820930489	6372079417921901198	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 17:00:49+00	963	4418401468820930489	6372079417921901198	2026-11-13	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-13 17:00:56+00	964	4418401468820930489	6372079417921901198	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 17:11:41+00	965	4245334828098805297	7526836889191502803	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 17:12:53+00	966	4245334828098805297	7526836889191502803	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 17:13:22+00	967	4245334828098805297	7526836889191502803	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 17:14:26+00	968	4245334828098805297	7526836889191502803	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 18:01:33+00	969	7970477307561569095	6363794783972361079	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 18:02:00+00	970	7970477307561569095	6363794783972361079	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 18:03:28+00	971	7970477307561569095	6363794783972361079	2026-11-13	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-13 18:03:57+00	972	7970477307561569095	6363794783972361079	2026-11-13	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-13 18:04:22+00	973	7970477307561569095	6363794783972361079	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 18:26:40+00	974	3169478819879034887	4270958596871583112	2026-11-13	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-13 19:25:04+00	975	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 19:25:11+00	976	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 19:26:24+00	977	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 19:27:30+00	978	6671945176420243440	4475487274512011681	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 19:28:31+00	979	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 19:29:27+00	980	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-13 19:30:13+00	981	6671945176420243440	4475487274512011681	2026-11-13	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-13 19:30:55+00	982	6671945176420243440	4475487274512011681	2026-11-13	0	\N	demo.test	/panier	Panier	\N
1	2026-11-13 20:20:12+00	983	546299615371347917	2619040754321791281	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 20:21:37+00	984	546299615371347917	2619040754321791281	2026-11-13	0	\N	demo.test	/contact	Contact	\N
1	2026-11-13 21:29:11+00	985	8284804915500124498	4836193036126648697	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 22:11:06+00	986	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 22:11:48+00	987	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 22:12:01+00	988	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-13 22:13:11+00	989	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-13 22:13:39+00	990	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-13 22:14:25+00	991	2431512758224972345	4859751122521704863	2026-11-13	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-13 22:15:37+00	992	2431512758224972345	4859751122521704863	2026-11-13	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-13 22:15:58+00	993	2431512758224972345	4859751122521704863	2026-11-13	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-13 23:00:21+00	994	8728864949674483178	5586842682652488795	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-13 23:01:41+00	995	8728864949674483178	5586842682652488795	2026-11-14	0	\N	demo.test	/contact	Contact	\N
1	2026-11-14 00:14:20+00	996	2842131727909421505	305167955852606436	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 00:20:01+00	997	7180425655644084600	6942728084158740694	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 00:20:34+00	998	7180425655644084600	6942728084158740694	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 00:52:30+00	999	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 00:53:21+00	1000	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 00:53:33+00	1001	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 00:54:16+00	1002	7821448629700687387	4158680220279550145	2026-11-14	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-14 00:54:31+00	1003	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-14 00:54:46+00	1004	893540666917218369	4392484688342228515	2026-11-14	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-14 00:54:58+00	1005	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 00:55:11+00	1006	893540666917218369	4392484688342228515	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 00:55:40+00	1007	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-14 00:56:51+00	1008	7821448629700687387	4158680220279550145	2026-11-14	0	\N	demo.test	/panier	Panier	\N
1	2026-11-14 03:31:26+00	1009	9137339170023793263	7429040917106347137	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 03:32:32+00	1010	9137339170023793263	7429040917106347137	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 03:47:36+00	1011	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 03:49:05+00	1012	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 03:49:14+00	1013	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-14 03:50:19+00	1014	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-14 03:51:06+00	1015	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 03:52:29+00	1016	1726076771645704405	6818711382752235851	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 03:54:39+00	1017	2022480828652478900	8377652082415067503	2026-11-14	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-14 03:54:43+00	1018	8073102931096197470	4328445391109996640	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 03:54:58+00	1019	2022480828652478900	8377652082415067503	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 04:33:58+00	1020	56522120757010714	272649590082326288	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 05:21:00+00	1021	2907547495780194679	6905977142539269174	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 07:22:01+00	1022	5515717100220991572	7303579001356926906	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 07:22:41+00	1023	5515717100220991572	7303579001356926906	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 07:23:38+00	1024	5515717100220991572	7303579001356926906	2026-11-14	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-14 07:24:40+00	1025	5515717100220991572	7303579001356926906	2026-11-14	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-14 07:39:20+00	1026	2950543135107818747	6961644765838819402	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 08:30:08+00	1027	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 08:30:39+00	1028	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 08:32:05+00	1029	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-14 08:33:03+00	1030	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-14 08:33:30+00	1031	6418394753815621781	6003327316689101437	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 08:33:49+00	1032	8831126330665116985	7490142366060606459	2026-11-14	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-14 08:34:01+00	1033	6418394753815621781	6003327316689101437	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 08:34:59+00	1034	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/panier	Panier	\N
1	2026-11-14 08:35:42+00	1035	8831126330665116985	7490142366060606459	2026-11-14	0	\N	demo.test	/commande	Commande	\N
1	2026-11-14 09:42:38+00	1036	1887220239955778619	8626999827855031699	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 09:43:44+00	1037	1887220239955778619	8626999827855031699	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 12:43:15+00	1038	6865181938637224922	3931490021488573557	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 12:43:55+00	1039	6865181938637224922	3931490021488573557	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 13:09:47+00	1040	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 13:10:51+00	1041	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 13:11:07+00	1042	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 13:11:19+00	1043	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 13:12:52+00	1044	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-14 13:13:21+00	1045	3720076283188365920	8040559633645044155	2026-11-14	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-14 14:13:08+00	1046	5679001301021258438	6979456611335344552	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 14:40:35+00	1047	4370815701028320083	829533408167196286	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 16:33:19+00	1048	209993719354173712	9071153702980526497	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 16:34:30+00	1049	209993719354173712	9071153702980526497	2026-11-14	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 16:35:20+00	1050	209993719354173712	9071153702980526497	2026-11-14	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 16:36:33+00	1051	209993719354173712	9071153702980526497	2026-11-14	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-14 16:37:11+00	1052	209993719354173712	9071153702980526497	2026-11-14	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 16:37:21+00	1053	209993719354173712	9071153702980526497	2026-11-14	0	\N	demo.test	/panier	Panier	\N
1	2026-11-14 19:02:03+00	1054	2917513417088122679	430348320460603806	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 20:20:43+00	1055	5488908242730510533	429519762465589883	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 21:57:09+00	1056	6057663723173840749	6454874908314175402	2026-11-14	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 22:13:54+00	1057	3511035894082781821	9194400107443490636	2026-11-14	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 23:41:04+00	1058	7707867281698224393	509125167404091750	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-14 23:42:12+00	1059	7707867281698224393	509125167404091750	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 23:42:43+00	1060	7373842140885858554	288311781423353146	2026-11-15	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-14 23:42:46+00	1061	7707867281698224393	509125167404091750	2026-11-15	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-14 23:43:00+00	1062	7707867281698224393	509125167404091750	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 23:43:50+00	1063	7373842140885858554	288311781423353146	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-14 23:44:06+00	1064	7707867281698224393	509125167404091750	2026-11-15	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-14 23:48:39+00	1065	6078297972190810022	7156399462629254177	2026-11-15	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-15 00:42:45+00	1066	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 00:43:15+00	1067	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 00:43:51+00	1068	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 00:44:19+00	1069	4862259395718045973	430348320460603806	2026-11-15	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-15 00:44:50+00	1070	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 00:45:45+00	1071	4862259395718045973	430348320460603806	2026-11-15	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-15 00:45:59+00	1072	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 00:47:22+00	1073	4862259395718045973	430348320460603806	2026-11-15	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-15 00:48:49+00	1074	4862259395718045973	430348320460603806	2026-11-15	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-15 02:16:51+00	1075	7285689985845139226	7934400188398226962	2026-11-15	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-15 02:17:06+00	1076	7285689985845139226	7934400188398226962	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 03:21:10+00	1077	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 03:22:36+00	1078	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 03:24:00+00	1079	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-15 03:24:15+00	1080	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 03:25:32+00	1081	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 03:26:08+00	1082	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-15 03:27:08+00	1083	8413068995053411470	8711854688416935625	2026-11-15	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-15 03:28:19+00	1084	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 03:29:13+00	1085	8413068995053411470	8711854688416935625	2026-11-15	0	\N	demo.test	/commande	Commande	\N
1	2026-11-15 03:44:59+00	1086	308019679995791606	103308645687380466	2026-11-15	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-15 03:46:22+00	1087	308019679995791606	103308645687380466	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 04:00:25+00	1088	322293817174120790	8920574328244728762	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 05:15:02+00	1089	205781514986427379	5144876957959371992	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 06:27:10+00	1090	8861548932282105906	746914651488005896	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 06:27:39+00	1091	8861548932282105906	746914651488005896	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 06:27:48+00	1092	8861548932282105906	746914651488005896	2026-11-15	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 06:28:30+00	1093	8861548932282105906	746914651488005896	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 06:29:37+00	1094	8861548932282105906	746914651488005896	2026-11-15	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 06:44:44+00	1095	4449278333182031178	6329020273553509111	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 06:46:02+00	1096	4449278333182031178	6329020273553509111	2026-11-15	0	\N	demo.test	/contact	Contact	\N
1	2026-11-15 06:52:06+00	1097	4060913015534442522	8196421285836071592	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 06:52:42+00	1098	4060913015534442522	8196421285836071592	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 06:53:09+00	1099	4060913015534442522	8196421285836071592	2026-11-15	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 06:54:16+00	1100	4060913015534442522	8196421285836071592	2026-11-15	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-15 06:55:06+00	1101	4060913015534442522	8196421285836071592	2026-11-15	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 06:56:00+00	1102	4060913015534442522	8196421285836071592	2026-11-15	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-15 06:56:33+00	1103	4060913015534442522	8196421285836071592	2026-11-15	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 07:08:34+00	1104	8543895706348340516	3814614842495786357	2026-11-15	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-15 07:09:08+00	1105	8543895706348340516	3814614842495786357	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 07:19:48+00	1106	1709705847459570102	4956655969350842210	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 07:20:52+00	1107	1709705847459570102	4956655969350842210	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 07:36:51+00	1108	2189836130303962229	5643783222515405610	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 07:37:50+00	1109	2189836130303962229	5643783222515405610	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 07:39:22+00	1110	2189836130303962229	5643783222515405610	2026-11-15	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 08:23:50+00	1111	6776485506764946324	2082071504486858202	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 08:24:49+00	1112	6776485506764946324	2082071504486858202	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 08:25:03+00	1113	6776485506764946324	2082071504486858202	2026-11-15	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-15 08:26:12+00	1114	6776485506764946324	2082071504486858202	2026-11-15	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-15 08:26:38+00	1115	6776485506764946324	2082071504486858202	2026-11-15	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 08:39:59+00	1116	1935857565648601635	436852183300640277	2026-11-15	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-15 11:03:56+00	1117	1444831577254247528	6342014686031036848	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 18:37:08+00	1118	543504401421266391	7660888184330871961	2026-11-15	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-15 19:44:21+00	1119	1877173975919364729	4470470328819737776	2026-11-15	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-15 19:44:38+00	1120	1877173975919364729	4470470328819737776	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 19:49:26+00	1121	1208554831639496962	5985198000866945888	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 20:07:03+00	1122	890525370028614080	7754263910607584820	2026-11-15	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-15 20:54:15+00	1123	8836114762036535961	2360643356253051619	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 21:11:06+00	1124	4331446103936729331	5003670489111512455	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 21:45:34+00	1125	9060384669534420877	618238222450597001	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 21:46:09+00	1126	9060384669534420877	618238222450597001	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 21:47:41+00	1127	9060384669534420877	618238222450597001	2026-11-15	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-15 22:01:26+00	1128	8885197463274851234	6617607376622252302	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 22:02:17+00	1129	1627634658150329483	6862927977916027515	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 22:03:30+00	1130	1627634658150329483	6862927977916027515	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 22:04:43+00	1131	1627634658150329483	6862927977916027515	2026-11-15	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 22:04:52+00	1132	1627634658150329483	6862927977916027515	2026-11-15	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-15 22:05:58+00	1133	1627634658150329483	6862927977916027515	2026-11-15	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 22:53:40+00	1134	6440087851555574841	4470925707723267290	2026-11-15	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 22:54:54+00	1135	6440087851555574841	4470925707723267290	2026-11-15	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 22:55:10+00	1136	6440087851555574841	4470925707723267290	2026-11-15	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-15 22:55:21+00	1137	6440087851555574841	4470925707723267290	2026-11-15	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-15 22:56:36+00	1138	6440087851555574841	4470925707723267290	2026-11-15	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 23:06:54+00	1139	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 23:08:08+00	1140	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 23:08:46+00	1141	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-15 23:09:40+00	1142	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 23:10:02+00	1143	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 23:11:12+00	1144	4114438201884549657	2138736046580237337	2026-11-16	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-15 23:12:34+00	1145	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 23:13:29+00	1146	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/panier	Panier	\N
1	2026-11-15 23:14:42+00	1147	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/commande	Commande	\N
1	2026-11-15 23:15:51+00	1148	4114438201884549657	2138736046580237337	2026-11-16	0	\N	demo.test	/merci	Merci	\N
1	2026-11-15 23:26:27+00	1149	5561574363098422193	4245842443827355528	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-15 23:27:59+00	1150	5561574363098422193	4245842443827355528	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-15 23:29:02+00	1151	5561574363098422193	4245842443827355528	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-15 23:29:44+00	1152	5561574363098422193	4245842443827355528	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 00:11:53+00	1153	5758625818579396480	272649590082326288	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 00:12:31+00	1154	5758625818579396480	272649590082326288	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 00:12:50+00	1155	5758625818579396480	272649590082326288	2026-11-16	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-16 00:13:23+00	1156	5758625818579396480	272649590082326288	2026-11-16	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-16 00:14:48+00	1157	5758625818579396480	272649590082326288	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-16 00:16:18+00	1158	5758625818579396480	272649590082326288	2026-11-16	0	\N	demo.test	/panier	Panier	\N
1	2026-11-16 01:19:36+00	1159	6233691703830997004	4767851036522776386	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 01:20:12+00	1160	6233691703830997004	4767851036522776386	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 01:21:22+00	1161	6233691703830997004	4767851036522776386	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-16 03:47:56+00	1162	4011938177859695148	1593039849812919711	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 03:56:04+00	1163	7754154333559241414	2457583453353314490	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 07:28:18+00	1164	6395120531012527191	9071153702980526497	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 07:28:25+00	1165	6395120531012527191	9071153702980526497	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 07:29:57+00	1166	6395120531012527191	9071153702980526497	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 07:30:19+00	1167	6395120531012527191	9071153702980526497	2026-11-16	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-16 07:31:41+00	1168	6395120531012527191	9071153702980526497	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 08:06:39+00	1169	8477408133560210989	2898278600972352560	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 08:42:51+00	1170	7532259810195158485	161842332624135682	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 08:43:47+00	1171	7532259810195158485	161842332624135682	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 08:44:29+00	1172	7532259810195158485	161842332624135682	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 08:45:00+00	1173	7532259810195158485	161842332624135682	2026-11-16	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-16 11:20:24+00	1174	425227676183092965	5620797051582371903	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 11:21:16+00	1175	425227676183092965	5620797051582371903	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 11:22:43+00	1176	425227676183092965	5620797051582371903	2026-11-16	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-16 11:23:14+00	1177	425227676183092965	5620797051582371903	2026-11-16	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-16 11:24:35+00	1178	425227676183092965	5620797051582371903	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 11:54:29+00	1179	2494579207626147915	5973147598781208730	2026-11-16	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-16 12:36:05+00	1180	6552423768108994172	2641903624954172590	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 12:37:24+00	1181	6552423768108994172	2641903624954172590	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 14:08:21+00	1182	8033203697014864143	6792232339074989471	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 14:08:27+00	1183	8033203697014864143	6792232339074989471	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 14:08:55+00	1184	8033203697014864143	6792232339074989471	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 14:09:15+00	1185	8033203697014864143	6792232339074989471	2026-11-16	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-16 14:25:34+00	1186	4625272833818056968	1971695824050700431	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 14:26:51+00	1187	4625272833818056968	1971695824050700431	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 15:13:48+00	1188	5387265294101083451	7956843900537385600	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 15:14:30+00	1189	5387265294101083451	7956843900537385600	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 18:18:31+00	1190	4890421134159077913	6480169986798436058	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 18:19:42+00	1191	4890421134159077913	6480169986798436058	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 18:20:21+00	1192	4890421134159077913	6480169986798436058	2026-11-16	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-16 18:21:33+00	1193	4890421134159077913	6480169986798436058	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 18:22:45+00	1194	4890421134159077913	6480169986798436058	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 18:50:58+00	1195	689250062558499555	1571983406752005597	2026-11-16	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-16 19:17:25+00	1196	8821450084883852268	4388622084549392793	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 19:18:15+00	1197	8821450084883852268	4388622084549392793	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 19:19:33+00	1198	8821450084883852268	4388622084549392793	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-16 20:27:08+00	1199	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 20:27:50+00	1200	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 20:28:39+00	1201	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-16 20:29:46+00	1202	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 20:30:03+00	1203	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 20:31:31+00	1204	5515736460147191165	1987219308835530342	2026-11-16	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-16 20:32:41+00	1205	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-16 20:34:03+00	1206	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/panier	Panier	\N
1	2026-11-16 20:34:38+00	1207	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/commande	Commande	\N
1	2026-11-16 20:34:52+00	1208	5515736460147191165	1987219308835530342	2026-11-16	0	\N	demo.test	/merci	Merci	\N
1	2026-11-16 21:22:12+00	1209	114208648711404912	536582078655896591	2026-11-16	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 21:23:38+00	1210	114208648711404912	536582078655896591	2026-11-16	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 23:20:32+00	1211	5519862040978271779	7101370402110440924	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 23:21:44+00	1212	996174551063741904	8612718188267282712	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-16 23:23:08+00	1213	996174551063741904	8612718188267282712	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-16 23:23:42+00	1214	996174551063741904	8612718188267282712	2026-11-17	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-16 23:24:13+00	1215	996174551063741904	8612718188267282712	2026-11-17	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-17 02:33:28+00	1216	6920719172076586156	6617607376622252302	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 02:35:00+00	1217	6920719172076586156	6617607376622252302	2026-11-17	0	\N	demo.test	/contact	Contact	\N
1	2026-11-17 05:14:08+00	1218	7734899796424534183	65871706946051770	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 05:14:35+00	1219	7734899796424534183	65871706946051770	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 07:28:45+00	1220	6916293299150150346	3102270599083847739	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 07:51:50+00	1221	152916600861822412	5906168594740740830	2026-11-17	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-17 09:23:21+00	1222	1525064263993988480	2599939830743120365	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 09:24:35+00	1223	1525064263993988480	2599939830743120365	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 09:25:47+00	1224	1525064263993988480	2599939830743120365	2026-11-17	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-17 09:27:08+00	1225	1525064263993988480	2599939830743120365	2026-11-17	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-17 09:27:32+00	1226	1525064263993988480	2599939830743120365	2026-11-17	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-17 09:29:03+00	1227	1525064263993988480	2599939830743120365	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 10:28:12+00	1228	1572578748650767583	7478268010483692622	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 10:28:51+00	1229	1572578748650767583	7478268010483692622	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 10:29:44+00	1230	1572578748650767583	7478268010483692622	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 10:30:38+00	1231	1572578748650767583	7478268010483692622	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 13:02:07+00	1232	860591025133654026	619966136288009667	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 13:03:07+00	1233	860591025133654026	619966136288009667	2026-11-17	0	\N	demo.test	/contact	Contact	\N
1	2026-11-17 13:05:01+00	1234	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 13:05:33+00	1235	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 13:06:07+00	1236	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 13:06:31+00	1237	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-17 13:06:37+00	1238	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 13:06:46+00	1239	9201371443089560290	4017821743670020389	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 13:32:31+00	1240	1126345853835165878	8524813118852042358	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 13:32:47+00	1241	1126345853835165878	8524813118852042358	2026-11-17	0	\N	demo.test	/contact	Contact	\N
1	2026-11-17 13:33:57+00	1242	6898985135674805011	8920574328244728762	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 13:35:00+00	1243	6898985135674805011	8920574328244728762	2026-11-17	0	\N	demo.test	/contact	Contact	\N
1	2026-11-17 14:56:19+00	1244	5853767282410491002	9147680938727049682	2026-11-17	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-17 14:56:34+00	1245	5853767282410491002	9147680938727049682	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 15:03:24+00	1246	4119899728711948248	96174775827041434	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 15:04:47+00	1247	4119899728711948248	96174775827041434	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 15:05:08+00	1248	4119899728711948248	96174775827041434	2026-11-17	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-17 15:12:21+00	1249	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 15:12:38+00	1250	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 15:12:43+00	1251	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 15:14:07+00	1252	2956365675752918318	7904440712495152445	2026-11-17	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-17 15:15:31+00	1253	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-17 15:15:50+00	1254	2956365675752918318	7904440712495152445	2026-11-17	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-17 15:16:35+00	1255	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-17 15:16:54+00	1256	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/panier	Panier	\N
1	2026-11-17 15:17:31+00	1257	4193122142772963088	8665866005562790636	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 15:17:43+00	1258	2956365675752918318	7904440712495152445	2026-11-17	0	\N	demo.test	/commande	Commande	\N
1	2026-11-17 20:57:16+00	1259	7257983312106954016	7067445388902823711	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 21:23:50+00	1260	1870045567790172290	4471377257394256914	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 21:24:13+00	1261	1870045567790172290	4471377257394256914	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 22:07:29+00	1262	4382679679785947562	1113560383952855351	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 22:39:24+00	1263	6693059290328252964	9123966817918758051	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 22:50:50+00	1264	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/	Accueil	\N
1	2026-11-17 22:51:04+00	1265	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 22:52:00+00	1266	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 22:52:59+00	1267	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 22:53:18+00	1268	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-17 22:54:01+00	1269	9171193620910264735	5657688430706574519	2026-11-17	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-17 22:54:56+00	1270	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-17 22:55:28+00	1271	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/panier	Panier	\N
1	2026-11-17 22:56:12+00	1272	9171193620910264735	5657688430706574519	2026-11-17	0	\N	demo.test	/commande	Commande	\N
1	2026-11-17 23:52:55+00	1273	2428552333363362761	1435919916500217361	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-17 23:53:00+00	1274	2428552333363362761	1435919916500217361	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 02:14:46+00	1275	6167023748090634886	5000329884033495694	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 03:00:33+00	1276	3838346254397922889	3743794137999213616	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 03:00:45+00	1277	3838346254397922889	3743794137999213616	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 03:56:33+00	1278	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 03:57:10+00	1279	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 03:58:24+00	1280	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-18 03:58:44+00	1281	5296362533026045765	475515101093255582	2026-11-18	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-18 04:00:07+00	1282	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 04:00:15+00	1283	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-18 04:00:57+00	1284	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 04:01:08+00	1285	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-18 04:02:28+00	1286	5296362533026045765	475515101093255582	2026-11-18	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-18 04:03:20+00	1287	5296362533026045765	475515101093255582	2026-11-18	0	\N	demo.test	/panier	Panier	\N
1	2026-11-18 05:20:06+00	1288	8281680153233673377	1564449151994455753	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 05:20:54+00	1289	8281680153233673377	1564449151994455753	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 05:44:54+00	1290	1796029662883126949	5712122588817536768	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 08:41:55+00	1291	2592760480759416391	3993609687691354148	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 09:48:21+00	1292	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 09:48:54+00	1293	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 09:50:19+00	1294	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-18 09:51:49+00	1295	4806530438463600482	5635746957887490118	2026-11-18	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-18 09:53:09+00	1296	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 09:53:34+00	1297	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-18 09:54:40+00	1298	4806530438463600482	5635746957887490118	2026-11-18	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-18 09:55:15+00	1299	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-18 09:55:31+00	1300	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 09:56:19+00	1301	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/panier	Panier	\N
1	2026-11-18 09:57:23+00	1302	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/commande	Commande	\N
1	2026-11-18 09:58:04+00	1303	4806530438463600482	5635746957887490118	2026-11-18	0	\N	demo.test	/merci	Merci	\N
1	2026-11-18 10:37:36+00	1304	6959768574754982273	660484540135778500	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 10:39:09+00	1305	6959768574754982273	660484540135778500	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 10:52:00+00	1306	1714313162098998808	32885400156897773	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 10:52:37+00	1307	1714313162098998808	32885400156897773	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 11:28:35+00	1308	8528198850421166853	6433988561486492615	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 12:37:37+00	1309	5825323209843939602	8536521327674179562	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 13:01:10+00	1310	2528932597712231827	430348320460603806	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 14:12:57+00	1311	6069505364562186258	8955754771116006738	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 14:14:11+00	1312	6069505364562186258	8955754771116006738	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 14:15:45+00	1313	6069505364562186258	8955754771116006738	2026-11-18	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-18 14:15:50+00	1314	6069505364562186258	8955754771116006738	2026-11-18	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-18 14:59:27+00	1315	9195818864628192044	272649590082326288	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 15:00:01+00	1316	9195818864628192044	272649590082326288	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 15:15:19+00	1317	6461802931156125886	7433674388416931509	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 15:15:29+00	1318	6461802931156125886	7433674388416931509	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 15:19:18+00	1319	865181058005579209	1554809784674426033	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 16:17:09+00	1320	2558638503691909805	6449524689421444948	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 16:18:42+00	1321	2558638503691909805	6449524689421444948	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 16:38:19+00	1322	1001022751184008342	9181443865400795222	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 16:39:10+00	1323	1001022751184008342	9181443865400795222	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 16:50:45+00	1324	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 16:52:10+00	1325	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 16:53:02+00	1326	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-18 16:53:36+00	1327	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 16:55:07+00	1328	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-18 16:56:29+00	1329	1470066555385831424	8533322951681397718	2026-11-18	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-18 16:57:58+00	1330	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 16:59:23+00	1331	1470066555385831424	8533322951681397718	2026-11-18	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-18 17:00:35+00	1332	1470066555385831424	8533322951681397718	2026-11-18	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-18 17:40:43+00	1333	5363439258952036107	3934541932252439079	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 17:41:44+00	1334	5363439258952036107	3934541932252439079	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 18:06:12+00	1335	9015335230382749925	8556293780258197514	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 18:07:09+00	1336	9015335230382749925	8556293780258197514	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 18:08:26+00	1337	9015335230382749925	8556293780258197514	2026-11-18	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-18 18:52:06+00	1338	6708192655057515806	8315511965523119701	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 18:53:02+00	1339	6708192655057515806	8315511965523119701	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 18:53:39+00	1340	6708192655057515806	8315511965523119701	2026-11-18	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-18 18:55:12+00	1341	6708192655057515806	8315511965523119701	2026-11-18	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-18 18:55:43+00	1342	6708192655057515806	8315511965523119701	2026-11-18	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-18 19:18:11+00	1343	7676789144995534043	9071153702980526497	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 19:18:55+00	1344	7676789144995534043	9071153702980526497	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 21:25:58+00	1345	1041652731206025731	4317728727728566508	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 21:27:19+00	1346	1041652731206025731	4317728727728566508	2026-11-18	0	\N	demo.test	/contact	Contact	\N
1	2026-11-18 21:54:33+00	1347	4419119450162358023	3046201519823314662	2026-11-18	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-18 22:42:37+00	1348	4137278220217798956	7618037515366491443	2026-11-18	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 22:43:18+00	1349	4137278220217798956	7618037515366491443	2026-11-18	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 23:23:57+00	1350	3138296678273111319	944968938548314511	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-18 23:24:39+00	1351	3138296678273111319	944968938548314511	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-18 23:25:18+00	1352	3138296678273111319	944968938548314511	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-18 23:26:28+00	1353	3138296678273111319	944968938548314511	2026-11-19	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-19 01:58:58+00	1354	8007394852787511270	430348320460603806	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 01:59:33+00	1355	8007394852787511270	430348320460603806	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 02:00:09+00	1356	8007394852787511270	430348320460603806	2026-11-19	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-19 02:01:00+00	1357	8007394852787511270	430348320460603806	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 04:11:54+00	1358	7376620206689415756	8920574328244728762	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 04:12:07+00	1359	7376620206689415756	8920574328244728762	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 04:14:27+00	1360	3257226689309496834	2271815510194797771	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 04:15:25+00	1361	3257226689309496834	2271815510194797771	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 05:09:51+00	1362	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 05:10:50+00	1363	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 05:12:00+00	1364	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-19 05:12:29+00	1365	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-19 05:12:43+00	1366	2037405558432905291	874264577268171393	2026-11-19	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-19 05:13:51+00	1367	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 05:14:21+00	1368	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/panier	Panier	\N
1	2026-11-19 05:15:52+00	1369	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/commande	Commande	\N
1	2026-11-19 05:16:30+00	1370	2037405558432905291	874264577268171393	2026-11-19	0	\N	demo.test	/merci	Merci	\N
1	2026-11-19 07:13:54+00	1371	1594526873695618132	6617607376622252302	2026-11-19	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-19 07:40:21+00	1372	6721338224027946494	1631735652674300326	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 08:17:53+00	1373	2630679854522849437	1416325918736055002	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 08:40:31+00	1374	4783260451752493285	8280802200780950179	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 08:40:51+00	1375	4783260451752493285	8280802200780950179	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 08:40:59+00	1376	4783260451752493285	8280802200780950179	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-19 09:41:09+00	1377	7696440703220602345	3384422873592274747	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 09:42:14+00	1378	7696440703220602345	3384422873592274747	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 09:42:45+00	1379	7696440703220602345	3384422873592274747	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-19 09:43:47+00	1380	7696440703220602345	3384422873592274747	2026-11-19	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-19 09:44:04+00	1381	7696440703220602345	3384422873592274747	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 11:04:58+00	1382	8652272781677604252	8176796214437331595	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 12:38:23+00	1383	66176850524386746	769563469245427037	2026-11-19	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-19 13:19:03+00	1384	4774342633741445991	5739995684171405033	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 14:08:59+00	1385	6680867517804367018	5781434025465844226	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 14:10:20+00	1386	6680867517804367018	5781434025465844226	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 14:11:07+00	1387	6680867517804367018	5781434025465844226	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-19 15:30:45+00	1388	4785630851763836068	4362513954610602030	2026-11-19	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-19 15:32:17+00	1389	4785630851763836068	4362513954610602030	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 16:28:30+00	1390	6198904816263475720	3303598877767431640	2026-11-19	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-19 16:30:03+00	1391	6198904816263475720	3303598877767431640	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 19:02:26+00	1392	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 19:03:17+00	1393	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 19:03:50+00	1394	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-19 19:04:26+00	1395	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-19 19:05:03+00	1396	2146711451912572380	3647620095731711481	2026-11-19	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-19 19:05:25+00	1397	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 19:05:36+00	1398	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-19 19:05:48+00	1399	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 19:07:00+00	1400	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/panier	Panier	\N
1	2026-11-19 19:07:09+00	1401	2146711451912572380	3647620095731711481	2026-11-19	0	\N	demo.test	/commande	Commande	\N
1	2026-11-19 19:07:56+00	1402	8850358598530748512	5403081157650809832	2026-11-19	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-19 19:08:24+00	1403	8850358598530748512	5403081157650809832	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 19:53:43+00	1404	904677664966941941	3443399879712673215	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 20:29:49+00	1405	9212994279278061744	8390077662785290484	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 20:30:15+00	1406	9212994279278061744	8390077662785290484	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 20:31:11+00	1407	9212994279278061744	8390077662785290484	2026-11-19	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-19 21:21:54+00	1408	5405673137760786940	4583241365217357851	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 21:22:43+00	1409	5405673137760786940	4583241365217357851	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 21:23:27+00	1410	5405673137760786940	4583241365217357851	2026-11-19	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-19 21:40:44+00	1411	5057676605258440910	7760241663348146595	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 21:41:36+00	1412	5057676605258440910	7760241663348146595	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 21:42:26+00	1413	5057676605258440910	7760241663348146595	2026-11-19	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-19 21:43:26+00	1414	5057676605258440910	7760241663348146595	2026-11-19	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-19 22:00:18+00	1415	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/	Accueil	\N
1	2026-11-19 22:00:32+00	1416	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 22:00:44+00	1417	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-19 22:02:08+00	1418	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-19 22:02:50+00	1419	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-19 22:03:04+00	1420	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-19 22:04:00+00	1421	5920616483945308538	4392339419699288429	2026-11-19	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 01:54:26+00	1422	5820583829096241688	9071153702980526497	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 01:54:44+00	1423	5820583829096241688	9071153702980526497	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 01:56:03+00	1424	5820583829096241688	9071153702980526497	2026-11-20	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-20 02:18:25+00	1425	6580716100250928048	272649590082326288	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 02:19:01+00	1426	6580716100250928048	272649590082326288	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 02:19:16+00	1427	6580716100250928048	272649590082326288	2026-11-20	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-20 02:20:36+00	1428	6580716100250928048	272649590082326288	2026-11-20	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-20 02:21:53+00	1429	6580716100250928048	272649590082326288	2026-11-20	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-20 02:22:00+00	1430	6580716100250928048	272649590082326288	2026-11-20	0	\N	demo.test	/panier	Panier	\N
1	2026-11-20 03:46:29+00	1431	5241087648306037066	3614551172681027241	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 03:47:27+00	1432	5241087648306037066	3614551172681027241	2026-11-20	0	\N	demo.test	/contact	Contact	\N
1	2026-11-20 04:36:25+00	1433	6154649016534549431	675211015403910568	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 04:37:33+00	1434	6154649016534549431	675211015403910568	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 06:05:20+00	1435	3869739449946915023	7089517331173918887	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 06:06:26+00	1436	3869739449946915023	7089517331173918887	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 06:07:48+00	1437	3869739449946915023	7089517331173918887	2026-11-20	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-20 06:09:19+00	1438	3869739449946915023	7089517331173918887	2026-11-20	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-20 06:10:08+00	1439	3869739449946915023	7089517331173918887	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 06:28:16+00	1440	335278014133747814	6558852910483354103	2026-11-20	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-20 08:29:31+00	1441	6275373335885639154	4222914137611763220	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 08:29:52+00	1442	6275373335885639154	4222914137611763220	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 09:36:05+00	1443	104942062629206542	5093660606404614347	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 09:37:08+00	1444	104942062629206542	5093660606404614347	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 10:55:39+00	1445	6581759912784605350	7059734013008443024	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 10:56:11+00	1446	6581759912784605350	7059734013008443024	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 10:56:28+00	1447	6581759912784605350	7059734013008443024	2026-11-20	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-20 11:13:47+00	1448	2743947333403612332	8862911957224855634	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 11:16:51+00	1449	1136538899319671039	1805359005233521559	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 11:17:51+00	1450	1136538899319671039	1805359005233521559	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 12:26:43+00	1451	751172829076641250	5575512371766991689	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 12:27:06+00	1452	751172829076641250	5575512371766991689	2026-11-20	0	\N	demo.test	/contact	Contact	\N
1	2026-11-20 13:21:39+00	1453	645779020568973448	1330758925496461318	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 13:22:28+00	1454	645779020568973448	1330758925496461318	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 13:23:41+00	1455	645779020568973448	1330758925496461318	2026-11-20	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-20 13:24:28+00	1456	645779020568973448	1330758925496461318	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 16:37:54+00	1457	2633971691841893447	7607143505769334205	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 16:39:18+00	1458	2633971691841893447	7607143505769334205	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 16:40:17+00	1459	2633971691841893447	7607143505769334205	2026-11-20	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-20 16:41:24+00	1460	2633971691841893447	7607143505769334205	2026-11-20	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-20 16:42:12+00	1461	2633971691841893447	7607143505769334205	2026-11-20	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-20 16:50:20+00	1462	5910108863396094000	6711479026419302901	2026-11-20	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-20 16:51:15+00	1463	5910108863396094000	6711479026419302901	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 17:51:49+00	1464	3009491917659946118	1949719674101928967	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 17:53:09+00	1465	3009491917659946118	1949719674101928967	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 17:53:30+00	1466	3009491917659946118	1949719674101928967	2026-11-20	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-20 17:57:05+00	1467	6942364904980646533	7322317779265340678	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 17:57:39+00	1468	6942364904980646533	7322317779265340678	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 17:58:06+00	1469	6942364904980646533	7322317779265340678	2026-11-20	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-20 17:59:30+00	1470	6942364904980646533	7322317779265340678	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 19:44:11+00	1471	4187884416930682478	842561089823448446	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 20:37:54+00	1472	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/	Accueil	\N
1	2026-11-20 20:39:11+00	1473	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-20 20:40:34+00	1474	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-20 20:41:00+00	1475	6466722855087052736	5152563145303958557	2026-11-20	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-20 20:41:53+00	1476	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/panier	Panier	\N
1	2026-11-20 20:42:12+00	1477	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/commande	Commande	\N
1	2026-11-20 20:43:44+00	1478	6466722855087052736	5152563145303958557	2026-11-20	0	\N	demo.test	/merci	Merci	\N
1	2026-11-21 01:17:49+00	1479	1754043601288103353	430348320460603806	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 01:18:20+00	1480	1754043601288103353	430348320460603806	2026-11-21	0	\N	demo.test	/contact	Contact	\N
1	2026-11-21 01:32:23+00	1481	7364928776567766962	8097414507755869522	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 01:33:05+00	1482	7364928776567766962	8097414507755869522	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 01:33:57+00	1483	7364928776567766962	8097414507755869522	2026-11-21	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-21 03:02:19+00	1484	5033723995864702379	5727373575343384050	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 03:03:38+00	1485	5033723995864702379	5727373575343384050	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 03:04:53+00	1486	5033723995864702379	5727373575343384050	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 03:05:32+00	1487	5033723995864702379	5727373575343384050	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 03:42:55+00	1488	7477943283793728005	755249811276290038	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 04:15:24+00	1489	8228563597235915908	6145498903154274096	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 04:16:16+00	1490	8228563597235915908	6145498903154274096	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 04:17:18+00	1491	8228563597235915908	6145498903154274096	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 04:18:13+00	1492	8228563597235915908	6145498903154274096	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 04:36:08+00	1493	3955306328282612607	3592962008882685891	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 04:37:22+00	1494	3955306328282612607	3592962008882685891	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 04:38:50+00	1495	3955306328282612607	3592962008882685891	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 04:39:15+00	1496	3955306328282612607	3592962008882685891	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 04:39:29+00	1497	3955306328282612607	3592962008882685891	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 04:41:02+00	1498	3955306328282612607	3592962008882685891	2026-11-21	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-21 04:56:39+00	1499	1664064912264882547	6219216212648400774	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 04:57:38+00	1500	1664064912264882547	6219216212648400774	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 04:58:30+00	1501	1664064912264882547	6219216212648400774	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 04:59:46+00	1502	1664064912264882547	6219216212648400774	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 05:00:51+00	1503	1664064912264882547	6219216212648400774	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 05:23:20+00	1504	2574540560433881088	3490593615479554111	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 05:44:38+00	1505	2678742108261909924	5776292999431836321	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 05:45:33+00	1506	2678742108261909924	5776292999431836321	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 05:47:07+00	1507	2678742108261909924	5776292999431836321	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 06:00:45+00	1508	2302875821815035552	7087622133135876516	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 06:01:57+00	1509	2302875821815035552	7087622133135876516	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 06:02:21+00	1510	6479440762709495847	8920574328244728762	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 06:02:34+00	1511	2302875821815035552	7087622133135876516	2026-11-21	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-21 06:04:06+00	1512	2302875821815035552	7087622133135876516	2026-11-21	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-21 07:16:31+00	1513	7845743634058899589	5860057776485091088	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 07:31:26+00	1514	8402987027125475459	4792259823981107700	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 07:31:57+00	1515	8402987027125475459	4792259823981107700	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 07:32:15+00	1516	8402987027125475459	4792259823981107700	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 07:33:30+00	1517	8402987027125475459	4792259823981107700	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 07:56:46+00	1518	5956788010057735596	556707204480553811	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 09:17:54+00	1519	7423016910485122446	6249500356814652827	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 09:18:49+00	1520	7423016910485122446	6249500356814652827	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 13:52:31+00	1521	2670318831711764828	2871968625874499454	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 16:21:00+00	1522	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 16:21:20+00	1523	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 16:22:46+00	1524	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 16:23:16+00	1525	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 16:24:33+00	1526	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-21 16:25:44+00	1527	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 16:27:01+00	1528	2378912876235845735	3539281571222798933	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 18:21:48+00	1529	5824422381484403114	1148960397140306875	2026-11-21	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-21 18:23:02+00	1530	5824422381484403114	1148960397140306875	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 18:36:36+00	1531	7316706911884661701	907451706001963825	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 18:42:43+00	1532	5382702002987453457	5978332232872696641	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 18:43:38+00	1533	5382702002987453457	5978332232872696641	2026-11-21	0	\N	demo.test	/contact	Contact	\N
1	2026-11-21 19:49:23+00	1534	5957497203651132695	8189947292582731277	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 19:56:17+00	1535	3735679755017312153	4671808903678749481	2026-11-21	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-21 19:56:22+00	1536	3735679755017312153	4671808903678749481	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 19:56:36+00	1537	8487816083891357103	5940250561106383233	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 19:57:14+00	1538	8487816083891357103	5940250561106383233	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 19:58:30+00	1539	8487816083891357103	5940250561106383233	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 19:58:58+00	1540	8487816083891357103	5940250561106383233	2026-11-21	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-21 19:59:17+00	1541	8487816083891357103	5940250561106383233	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 20:00:01+00	1542	8487816083891357103	5940250561106383233	2026-11-21	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-21 20:28:25+00	1543	2816868404654684251	590991244789820042	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 20:29:32+00	1544	1138624479921952190	7329957453326182889	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 20:29:43+00	1545	2816868404654684251	590991244789820042	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 20:30:10+00	1546	2816868404654684251	590991244789820042	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 20:30:12+00	1547	1138624479921952190	7329957453326182889	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 20:31:27+00	1548	2816868404654684251	590991244789820042	2026-11-21	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-21 20:31:37+00	1549	1138624479921952190	7329957453326182889	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 20:32:58+00	1550	2816868404654684251	590991244789820042	2026-11-21	0	\N	demo.test	/panier	Panier	\N
1	2026-11-21 20:33:27+00	1551	2816868404654684251	590991244789820042	2026-11-21	0	\N	demo.test	/commande	Commande	\N
1	2026-11-21 21:28:13+00	1552	5397009909248189244	344574788120693066	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 21:29:17+00	1553	5397009909248189244	344574788120693066	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 21:30:10+00	1554	5397009909248189244	344574788120693066	2026-11-21	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-21 22:20:47+00	1555	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 22:21:59+00	1556	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 22:23:10+00	1557	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 22:23:31+00	1558	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-21 22:24:35+00	1559	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 22:25:24+00	1560	7503981717931685464	9071558421753083795	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 22:27:22+00	1561	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/	Accueil	\N
1	2026-11-21 22:28:11+00	1562	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-21 22:28:29+00	1563	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-21 22:29:27+00	1564	7595339738255701948	6617607376622252302	2026-11-21	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-21 22:29:32+00	1565	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-21 22:29:38+00	1566	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/panier	Panier	\N
1	2026-11-21 22:31:12+00	1567	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/commande	Commande	\N
1	2026-11-21 22:32:42+00	1568	7595339738255701948	6617607376622252302	2026-11-21	0	\N	demo.test	/merci	Merci	\N
1	2026-11-21 22:59:43+00	1569	3098188153016514596	7167538608792676684	2026-11-21	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-21 23:00:17+00	1570	3098188153016514596	7167538608792676684	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 00:39:58+00	1571	369845094197301230	1698749048742221089	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 00:41:28+00	1572	369845094197301230	1698749048742221089	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 00:41:43+00	1573	369845094197301230	1698749048742221089	2026-11-22	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-22 00:42:12+00	1574	369845094197301230	1698749048742221089	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 05:18:57+00	1575	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 05:19:34+00	1576	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 05:20:41+00	1577	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 05:21:44+00	1578	8260521165424765246	2763291698643986485	2026-11-22	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-22 05:22:42+00	1579	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 05:23:48+00	1580	8260521165424765246	2763291698643986485	2026-11-22	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-22 05:24:04+00	1581	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 05:24:25+00	1582	8260521165424765246	2763291698643986485	2026-11-22	0	\N	demo.test	/commande	Commande	\N
1	2026-11-22 05:41:33+00	1583	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 05:42:59+00	1584	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 05:44:11+00	1585	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-22 05:45:18+00	1586	7952535229447373477	4139508766434802785	2026-11-22	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-22 05:45:25+00	1587	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 05:45:58+00	1588	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/commande	Commande	\N
1	2026-11-22 05:46:18+00	1589	7952535229447373477	4139508766434802785	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 06:20:35+00	1590	4747146590593361177	875771957864913855	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 06:21:40+00	1591	4747146590593361177	875771957864913855	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 06:47:05+00	1592	914795149065190301	5187082757521342162	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 06:47:37+00	1593	914795149065190301	5187082757521342162	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 06:49:10+00	1594	914795149065190301	5187082757521342162	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 06:49:29+00	1595	914795149065190301	5187082757521342162	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 07:03:06+00	1596	4492087477299351324	7280465432574115521	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 07:03:30+00	1597	4492087477299351324	7280465432574115521	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 07:04:20+00	1598	4492087477299351324	7280465432574115521	2026-11-22	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-22 07:04:40+00	1599	4492087477299351324	7280465432574115521	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 07:48:11+00	1600	4024392130487033810	980321007183617402	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 07:49:04+00	1601	4024392130487033810	980321007183617402	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 08:52:45+00	1602	4021868188925204265	6986244073858803329	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 08:53:20+00	1603	4021868188925204265	6986244073858803329	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 08:54:41+00	1604	4021868188925204265	6986244073858803329	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 08:54:56+00	1605	4021868188925204265	6986244073858803329	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 09:49:48+00	1606	4435397810815020729	9014003460917845088	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 09:51:06+00	1607	4435397810815020729	9014003460917845088	2026-11-22	0	\N	demo.test	/contact	Contact	\N
1	2026-11-22 09:57:59+00	1608	2099154968159465320	1665221626388910176	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 09:58:19+00	1609	2099154968159465320	1665221626388910176	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 12:45:36+00	1610	2665069497848339382	2831374028829032932	2026-11-22	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-22 12:46:22+00	1611	2665069497848339382	2831374028829032932	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 13:55:13+00	1612	5972306782411924162	736979953632089386	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 13:56:08+00	1613	5972306782411924162	736979953632089386	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 14:35:06+00	1614	3249949487892225732	1113650107330992043	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 14:46:44+00	1615	6476482839081323428	7377393831437900320	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 15:39:07+00	1616	8889701195393309152	8476941714896189320	2026-11-22	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-22 15:40:20+00	1617	8889701195393309152	8476941714896189320	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 16:07:06+00	1618	4084377563354956751	8021324529267653225	2026-11-22	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-22 16:08:20+00	1619	4084377563354956751	8021324529267653225	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:23:55+00	1620	7971890880301020473	6115123921643243160	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 17:25:00+00	1621	7971890880301020473	6115123921643243160	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:25:36+00	1622	7971890880301020473	6115123921643243160	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 17:27:05+00	1623	7971890880301020473	6115123921643243160	2026-11-22	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-22 17:27:54+00	1624	7971890880301020473	6115123921643243160	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:29:25+00	1625	7971890880301020473	6115123921643243160	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 17:37:53+00	1626	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 17:39:00+00	1627	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 17:39:05+00	1628	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:40:13+00	1629	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:40:19+00	1630	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 17:40:25+00	1631	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 17:40:44+00	1632	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:40:58+00	1633	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-22 17:41:27+00	1634	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:41:34+00	1635	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-22 17:41:51+00	1636	265636333640588048	272649590082326288	2026-11-22	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-22 17:42:39+00	1637	2662647500700115031	4828275967978392023	2026-11-22	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-22 17:42:49+00	1638	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 17:44:01+00	1639	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 17:44:02+00	1640	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 17:45:02+00	1641	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/commande	Commande	\N
1	2026-11-22 17:45:29+00	1642	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 17:46:10+00	1643	2662647500700115031	4828275967978392023	2026-11-22	0	\N	demo.test	/merci	Merci	\N
1	2026-11-22 17:47:03+00	1644	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/commande	Commande	\N
1	2026-11-22 17:47:22+00	1645	265636333640588048	272649590082326288	2026-11-22	0	\N	demo.test	/merci	Merci	\N
1	2026-11-22 18:52:04+00	1646	7332416159440934135	8409604265068808533	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 18:52:45+00	1647	7332416159440934135	8409604265068808533	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 18:53:13+00	1648	7332416159440934135	8409604265068808533	2026-11-22	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-22 18:53:23+00	1649	7332416159440934135	8409604265068808533	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 18:53:43+00	1650	7332416159440934135	8409604265068808533	2026-11-22	0	\N	demo.test	/produits/chaise-bistrot	Produit : chaise-bistrot	\N
1	2026-11-22 18:54:16+00	1651	7332416159440934135	8409604265068808533	2026-11-22	1	Panier › Ajout	demo.test	/produits/chaise-bistrot	\N	{"produit": "chaise-bistrot"}
1	2026-11-22 19:06:56+00	1652	6608119254674448384	820289167234158520	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 20:33:11+00	1653	3069715565549397340	5594006346020053534	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 20:34:32+00	1654	3069715565549397340	5594006346020053534	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 20:35:57+00	1655	3069715565549397340	5594006346020053534	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 21:02:09+00	1656	1200273293004752924	5638735133359903355	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 21:02:43+00	1657	1200273293004752924	5638735133359903355	2026-11-22	0	\N	demo.test	/contact	Contact	\N
1	2026-11-22 21:30:41+00	1658	1075082616891054688	9071153702980526497	2026-11-22	0	\N	demo.test	/blog/entretenir-le-bois	Blog : entretenir-le-bois	\N
1	2026-11-22 22:13:05+00	1659	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 22:13:22+00	1660	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 22:14:25+00	1661	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/produits/lampe-atelier	Produit : lampe-atelier	\N
1	2026-11-22 22:15:10+00	1662	1654805726007570797	6617607376622252302	2026-11-22	1	Panier › Ajout	demo.test	/produits/lampe-atelier	\N	{"produit": "lampe-atelier"}
1	2026-11-22 22:16:29+00	1663	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 22:17:23+00	1664	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 22:18:12+00	1665	1654805726007570797	6617607376622252302	2026-11-22	0	\N	demo.test	/panier	Panier	\N
1	2026-11-22 22:57:51+00	1666	1997474469274368972	7099701955583060308	2026-11-22	0	\N	demo.test	/	Accueil	\N
1	2026-11-22 22:58:58+00	1667	1997474469274368972	7099701955583060308	2026-11-22	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 22:59:10+00	1668	1997474469274368972	7099701955583060308	2026-11-22	0	\N	demo.test	/produits/tapis-laine	Produit : tapis-laine	\N
1	2026-11-22 22:59:22+00	1669	1997474469274368972	7099701955583060308	2026-11-22	1	Panier › Ajout	demo.test	/produits/tapis-laine	\N	{"produit": "tapis-laine"}
1	2026-11-22 22:59:30+00	1670	1997474469274368972	7099701955583060308	2026-11-22	0	\N	demo.test	/produits/table-ferme	Produit : table-ferme	\N
1	2026-11-22 23:00:46+00	1671	1997474469274368972	7099701955583060308	2026-11-23	1	Panier › Ajout	demo.test	/produits/table-ferme	\N	{"produit": "table-ferme"}
1	2026-11-22 23:00:51+00	1672	1997474469274368972	7099701955583060308	2026-11-23	0	\N	demo.test	/produits	Catalogue	\N
1	2026-11-22 23:24:56+00	1673	8924016200639811374	7512381313375367570	2026-11-23	0	\N	demo.test	/blog/choisir-une-lampe	Blog : choisir-une-lampe	\N
1	2026-11-24 10:00:00+00	1674	3894083296383491043	6622815908862368962	2026-11-24	0	\N	demo.test	/telechargements	Page /telechargements	\N
1	2026-11-24 10:00:10+00	1675	3894083296383491043	6622815908862368962	2026-11-24	1	outlink	demo.test	/telechargements	\N	{"target_host": "exemple.org"}
1	2026-11-24 10:00:20+00	1676	3894083296383491043	6622815908862368962	2026-11-24	1	download	demo.test	/telechargements	\N	{"target_host": "cdn.exemple.org"}
1	2026-11-24 10:00:30+00	1677	3894083296383491043	6622815908862368962	2026-11-24	1	download	demo.test	/telechargements	\N	{"version": "2.1"}
1	2026-11-24 10:00:40+00	1678	3894083296383491043	6622815908862368962	2026-11-24	1	matomo_goal	demo.test	/telechargements	\N	{"goal_id": 7, "revenue": 12.5}
1	2026-11-24 10:00:50+00	1679	3894083296383491043	6622815908862368962	2026-11-24	1	outlink	demo.test	/telechargements	\N	{"lien": "sans prédicat"}
1	2026-11-24 10:01:00+00	1680	3894083296383491043	6622815908862368962	2026-11-24	1	Acheter	demo.test	/telechargements	\N	{"montant": 3}
1	2026-11-24 10:01:10+00	1681	3894083296383491043	6622815908862368962	2026-11-24	0	\N	demo.test	/merci	Page /merci	\N
1	2026-11-25 08:00:00+00	1693	-5706695602357256920	7856578602007361302	2026-11-25	0	\N	demo.test	/import	Import	\N
1	2026-11-25 08:01:00+00	1694	-5706695602357256920	7856578602007361302	2026-11-25	1	Comparer	demo.test	/import	\N	{"label": null, "value": null, "category": "Clic"}
1	2026-11-25 08:02:00+00	1695	-5706695602357256920	7856578602007361302	2026-11-25	1	matomo_goal	demo.test	/import	\N	{"goal_id": 7, "revenue": 9.0}
1	2026-11-26 22:59:00+00	1696	-5709234124100879610	2366278021495470732	2026-11-26	0	\N	demo.test	/import/b	Import B	\N
1	2026-11-26 23:10:00+00	1697	-5709234124100879610	2366278021495470732	2026-11-27	1	outlink	demo.test	/import/b	\N	{"target_host": "exemple.org"}
3	2026-11-10 15:00:00+00	1715	6255136436563755358	766513652407179591	2026-11-10	0	\N	demo.test	/	Page /	\N
3	2026-11-10 15:05:00+00	1716	315186398474393221	5245062229552964560	2026-11-10	0	\N	demo.test	/b	Page /b	\N
\.


--
-- Data for Name: events_y2026m12; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.events_y2026m12 (project_id, ts, id, session_id, visitor_id, day, kind, name, host, path, title, props) FROM stdin;
1	2026-12-05 01:22:12.537274+00	1682	2140240213979717953	8480477606671380489	2026-12-05	0	\N	demo.test	/	Accueil	\N
1	2026-12-05 01:22:12.544191+00	1683	2140240213979717953	8480477606671380489	2026-12-05	0	\N	demo.test	/tarifs	Tarifs	\N
1	2026-12-05 01:22:12.948347+00	1684	2140240213979717953	8480477606671380489	2026-12-05	0	\N	demo.test	/compte	Compte	\N
1	2026-12-05 01:22:12.948347+00	1685	2140240213979717953	8480477606671380489	2026-12-05	1	Connexion	demo.test	/compte	\N	\N
1	2026-12-05 01:22:12.95159+00	1686	5830472444214008374	2000645232234948026	2026-12-05	0	\N	demo.test	/blog	\N	\N
1	2026-12-05 01:22:12.954787+00	1687	5830472444214008374	2000645232234948026	2026-12-05	1	Lecture	demo.test	/blog	\N	{"duree": 30}
1	2026-12-05 01:22:12.959113+00	1688	5687824067238705362	7212955175881423620	2026-12-05	0	\N	demo.test	/pont	Pont	\N
1	2026-12-05 01:22:12.963065+00	1689	5687824067238705362	7212955175881423620	2026-12-05	1	Acheter	demo.test	/pont	\N	{"label": "Lampe", "value": 2.0, "category": "Clic"}
1	2026-12-05 01:22:12.966185+00	1690	5687824067238705362	7212955175881423620	2026-12-05	1	outlink	demo.test	/pont	\N	{"target_host": "exemple.org"}
1	2026-12-05 01:22:12.969524+00	1691	5687824067238705362	7212955175881423620	2026-12-05	1	download	demo.test	/pont	\N	{"target_host": "demo.test"}
1	2026-12-05 01:22:12.972887+00	1692	5687824067238705362	7212955175881423620	2026-12-05	1	matomo_goal	demo.test	/pont	\N	{"goal_id": 7, "revenue": 5.0}
2	2026-12-04 10:00:00+00	1714	134985261569064307	7879982292821979417	2026-12-04	0	\N	demo.test	/retour	Page /retour	\N
\.


--
-- Data for Name: funnels; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.funnels (id, project_id, name, steps, created_by, created_at, updated_at, deleted_at) FROM stdin;
1	1	Achat	[{"kind": "page", "name": "Accueil", "match": "equals", "pattern": "/"}, {"kind": "page", "name": "Fiche", "match": "starts_with", "pattern": "/produits/"}, {"kind": "event", "name": "Ajout", "match": "equals", "pattern": "Panier › Ajout"}, {"kind": "page", "name": "Merci", "match": "ends_with", "pattern": "/merci"}]	1	2026-12-05 01:22:13.628761+00	2026-12-05 01:22:13.628761+00	\N
\.


--
-- Data for Name: goals; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.goals (id, project_id, name, kind, value, deleted_at) FROM stdin;
1	1	Merci	page	/merci	\N
2	1	Produits	page_prefix	/produits	\N
3	1	Ajout	event	Panier › Ajout	\N
4	1	Objectif 7	matomo	7	\N
\.


--
-- Data for Name: matomo_imported_visits; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.matomo_imported_visits (project_id, matomo_site_id, visit_id) FROM stdin;
1	900001	501
1	900001	502
\.


--
-- Data for Name: memberships; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.memberships (org_id, user_id, role, created_at) FROM stdin;
1	1	owner	2026-12-05 01:22:09.360036+00
2	2	owner	2026-12-05 01:22:10.629615+00
\.


--
-- Data for Name: organizations; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.organizations (id, name, created_at) FROM stdin;
1	Démo	2026-12-05 01:22:09.360036+00
2	Autre organisation	2026-12-05 01:22:10.629615+00
\.


--
-- Data for Name: projects; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.projects (id, org_id, name, public_key, timezone, domains, settings, created_at, archived_at, matomo_site_id, audience_retention_days) FROM stdin;
1	1	Reprise boutique	b845a0311fabadc45b6ebb60	Europe/Paris	{demo.test}	{"recording": {"max_mb": 500, "sample": 100, "enabled": true, "mask_text": false, "retention_days": 30}}	2026-12-05 01:22:11.520619+00	\N	900001	800
2	1	Reprise archives	c8eac4b76f30cb359de954d8	UTC	{demo.test}	{}	2026-12-05 01:22:21.733357+00	\N	900002	800
3	2	Reprise autre	203cb5d024f2868e61ed803b	America/New_York	{demo.test}	{}	2026-12-05 01:22:23.552764+00	\N	\N	800
\.


--
-- Data for Name: recordings; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.recordings (project_id, id, visitor_id, started_at, last_at, active_ms, events, chunks, bytes, raw_bytes, clicks, pages, entry_host, entry_path, device, browser, os, view_w, view_h, last_action_ms) FROM stdin;
1	0123456789abcdef0123456789abcdef	2000645232234948026	2026-12-05 01:22:12.973211+00	2026-12-05 01:22:12.983211+00	0	2	1	174	228	0	1	demo.test	/blog	1	Chrome	Windows	1280	720	\N
\.


--
-- Data for Name: schema_migrations; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.schema_migrations (version, name, applied_at) FROM stdin;
1	init	2026-12-05 01:22:05.663339+00
2	funnels	2026-12-05 01:22:05.709238+00
3	recordings	2026-12-05 01:22:05.718357+00
4	visitors	2026-12-05 01:22:05.726989+00
5	matomo	2026-12-05 01:22:05.736194+00
6	matomo_import	2026-12-05 01:22:05.740773+00
7	goals	2026-12-05 01:22:05.745803+00
8	audience_archive	2026-12-05 01:22:05.755114+00
\.


--
-- Data for Name: sessions_y2026m05; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.sessions_y2026m05 (project_id, id, visitor_id, identified, started_at, last_at, day, entry_host, entry_path, exit_path, pageviews, events, channel, referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang, screen_w, country) FROM stdin;
1	1446216531327022758	4900783932596726097	t	2026-05-17 12:00:00+00	2026-05-17 12:00:00+00	2026-05-17	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	2007578758263691502	4900783932596726097	t	2026-05-25 12:00:00+00	2026-05-25 12:00:00+00	2026-05-25	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	6984684688314645842	4900783932596726097	t	2026-05-11 12:00:00+00	2026-05-11 12:00:00+00	2026-05-11	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	308917732597355874	6446161339810236477	t	2026-05-11 12:00:00+00	2026-05-11 12:00:00+00	2026-05-11	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	2557611699870708859	6575153306945103130	t	2026-05-19 12:00:00+00	2026-05-19 12:00:00+00	2026-05-19	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	7642310583303724935	6575153306945103130	t	2026-05-05 12:00:00+00	2026-05-05 12:00:00+00	2026-05-05	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	5179262766787716943	6446161339810236477	t	2026-05-12 12:00:00+00	2026-05-12 12:00:00+00	2026-05-12	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	9190504300094235688	5141165393339570953	t	2026-05-09 12:00:00+00	2026-05-09 12:00:00+00	2026-05-09	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	3487664934973408913	6446161339810236477	t	2026-05-26 12:00:00+00	2026-05-26 12:00:00+00	2026-05-26	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	8940100786363210354	6446161339810236477	t	2026-05-18 12:00:00+00	2026-05-18 12:00:00+00	2026-05-18	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	129865769515820946	6446161339810236477	t	2026-05-04 12:00:00+00	2026-05-04 12:00:00+00	2026-05-04	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	9042264300203481018	2959738203861307680	f	2026-05-11 12:00:00+00	2026-05-11 12:00:00+00	2026-05-11	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
\.


--
-- Data for Name: sessions_y2026m10; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.sessions_y2026m10 (project_id, id, visitor_id, identified, started_at, last_at, day, entry_host, entry_path, exit_path, pageviews, events, channel, referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang, screen_w, country) FROM stdin;
1	1160156349843865939	3669339766224661915	f	2026-10-31 23:50:00+00	2026-11-01 00:05:00+00	2026-11-01	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
\.


--
-- Data for Name: sessions_y2026m11; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.sessions_y2026m11 (project_id, id, visitor_id, identified, started_at, last_at, day, entry_host, entry_path, exit_path, pageviews, events, channel, referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang, screen_w, country) FROM stdin;
3	6255136436563755358	766513652407179591	f	2026-11-10 15:00:00+00	2026-11-10 15:00:00+00	2026-11-10	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
3	315186398474393221	5245062229552964560	t	2026-11-10 15:05:00+00	2026-11-10 15:05:00+00	2026-11-10	demo.test	/b	/b	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	3043286308236470473	8920574328244728762	t	2026-11-12 03:50:48+00	2026-11-12 03:51:58+00	2026-11-12	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5241087648306037066	3614551172681027241	f	2026-11-20 03:46:29+00	2026-11-20 03:47:27+00	2026-11-20	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	751172829076641250	5575512371766991689	f	2026-11-20 12:26:43+00	2026-11-20 12:27:06+00	2026-11-20	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2138137700410452156	3527319940179415829	f	2026-11-08 23:59:04+00	2026-11-08 23:59:04+00	2026-11-09	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6865181938637224922	3931490021488573557	f	2026-11-14 12:43:15+00	2026-11-14 12:43:55+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	298268154616076535	1944963170367932791	f	2026-11-11 20:32:51+00	2026-11-11 20:34:11+00	2026-11-11	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2248802293730507904	3949314069032377751	f	2026-11-12 10:44:18+00	2026-11-12 10:46:35+00	2026-11-12	demo.test	/	/produits/lampe-atelier	4	4	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7729654558344888057	3422495458930422156	f	2026-11-12 04:45:06+00	2026-11-12 04:50:48+00	2026-11-12	demo.test	/	/produits/table-ferme	5	7	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7952535229447373477	4139508766434802785	f	2026-11-22 05:41:33+00	2026-11-22 05:46:18+00	2026-11-22	demo.test	/	/panier	6	7	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6338508145865400675	7089517331173918887	f	2026-11-04 14:58:27+00	2026-11-04 14:58:27+00	2026-11-04	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6935366221027303386	7478268010483692622	f	2026-11-02 16:28:01+00	2026-11-02 16:29:57+00	2026-11-02	demo.test	/	/produits/chaise-bistrot	3	3	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4481637634544541184	874264577268171393	f	2026-11-03 11:48:58+00	2026-11-03 11:49:42+00	2026-11-03	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6024544966716445148	2553018262663754236	f	2026-11-13 07:53:49+00	2026-11-13 08:01:17+00	2026-11-13	demo.test	/	/merci	10	11	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1935857565648601635	436852183300640277	f	2026-11-15 08:39:59+00	2026-11-15 08:39:59+00	2026-11-15	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1244005462738534666	5152563145303958557	f	2026-11-05 09:31:39+00	2026-11-05 09:31:39+00	2026-11-05	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	860591025133654026	619966136288009667	f	2026-11-17 13:02:07+00	2026-11-17 13:03:07+00	2026-11-17	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7015706325330698566	1949719674101928967	f	2026-11-04 17:52:12+00	2026-11-04 17:53:53+00	2026-11-04	demo.test	/	/produits/lampe-atelier	3	3	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9051282970647819296	2599939830743120365	f	2026-11-02 22:19:28+00	2026-11-02 22:19:28+00	2026-11-02	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3081665049988384340	944968938548314511	f	2026-11-03 05:33:57+00	2026-11-03 05:39:38+00	2026-11-03	demo.test	/	/panier	5	6	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2378912876235845735	3539281571222798933	f	2026-11-21 16:21:00+00	2026-11-21 16:27:01+00	2026-11-21	demo.test	/	/produits	7	7	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8404707508565258496	2871968625874499454	f	2026-11-05 22:15:45+00	2026-11-05 22:15:45+00	2026-11-05	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5519862040978271779	7101370402110440924	f	2026-11-16 23:20:32+00	2026-11-16 23:20:32+00	2026-11-17	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2956365675752918318	7904440712495152445	f	2026-11-17 15:12:21+00	2026-11-17 15:17:43+00	2026-11-17	demo.test	/	/commande	7	9	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4365004070453572107	5310691076191627765	f	2026-11-03 06:13:36+00	2026-11-03 06:17:59+00	2026-11-03	demo.test	/	/panier	5	6	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	9060384669534420877	618238222450597001	f	2026-11-15 21:45:34+00	2026-11-15 21:47:41+00	2026-11-15	demo.test	/	/produits/table-ferme	3	3	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3856091736777726925	736979953632089386	f	2026-11-07 07:04:54+00	2026-11-07 07:06:54+00	2026-11-07	demo.test	/	/produits/tapis-laine	3	3	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7373842140885858554	288311781423353146	f	2026-11-14 23:42:43+00	2026-11-14 23:43:50+00	2026-11-15	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5363439258952036107	3934541932252439079	f	2026-11-18 17:40:43+00	2026-11-18 17:41:44+00	2026-11-18	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1138624479921952190	7329957453326182889	f	2026-11-21 20:29:32+00	2026-11-21 20:31:37+00	2026-11-21	demo.test	/	/produits/lampe-atelier	3	3	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6395120531012527191	9071153702980526497	t	2026-11-16 07:28:18+00	2026-11-16 07:31:41+00	2026-11-16	demo.test	/	/produits	4	5	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6898985135674805011	8920574328244728762	t	2026-11-17 13:33:57+00	2026-11-17 13:35:00+00	2026-11-17	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3714711319810742235	6132814662097247468	f	2026-11-11 17:34:03+00	2026-11-11 17:39:10+00	2026-11-11	demo.test	/	/commande	6	7	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4425248381018118707	1665221626388910176	f	2026-11-07 07:05:48+00	2026-11-07 07:11:57+00	2026-11-07	demo.test	/	/merci	7	9	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6180926880797916743	4012755097344772443	f	2026-11-11 18:57:22+00	2026-11-11 18:57:22+00	2026-11-11	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7113398834808644046	8524813118852042358	f	2026-11-02 04:16:52+00	2026-11-02 04:20:40+00	2026-11-02	demo.test	/	/produits/table-ferme	4	4	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3985287512459099486	159103229786885133	f	2026-11-13 15:32:56+00	2026-11-13 15:34:01+00	2026-11-13	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4024392130487033810	980321007183617402	f	2026-11-22 07:48:11+00	2026-11-22 07:49:04+00	2026-11-22	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5679001301021258438	6979456611335344552	f	2026-11-14 14:13:08+00	2026-11-14 14:13:08+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2880606507794504069	3239625493728715271	f	2026-11-08 07:22:40+00	2026-11-08 07:22:40+00	2026-11-08	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7180425655644084600	6942728084158740694	f	2026-11-14 00:20:01+00	2026-11-14 00:20:34+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4011938177859695148	1593039849812919711	f	2026-11-16 03:47:56+00	2026-11-16 03:47:56+00	2026-11-16	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6475076660585444198	6558852910483354103	f	2026-11-04 10:44:24+00	2026-11-04 10:45:09+00	2026-11-04	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3293626438795137836	6449524689421444948	f	2026-11-02 00:40:41+00	2026-11-02 00:43:15+00	2026-11-02	demo.test	/	/produits	7	7	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5648159651832726324	9071153702980526497	t	2026-11-07 16:31:29+00	2026-11-07 16:32:20+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3752255343479590114	8787281280731524780	f	2026-11-11 09:02:43+00	2026-11-11 09:04:17+00	2026-11-11	demo.test	/blog/entretenir-le-bois	/produits	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4492087477299351324	7280465432574115521	f	2026-11-22 07:03:06+00	2026-11-22 07:04:40+00	2026-11-22	demo.test	/	/produits	4	4	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8665934454175333067	7671342411451618546	f	2026-11-10 16:39:58+00	2026-11-10 16:43:04+00	2026-11-10	demo.test	/	/produits/table-ferme	3	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8543895706348340516	3814614842495786357	f	2026-11-15 07:08:34+00	2026-11-15 07:09:08+00	2026-11-15	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5728132467838471950	4139508766434802785	f	2026-11-06 23:50:08+00	2026-11-06 23:50:50+00	2026-11-07	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2907547495780194679	6905977142539269174	f	2026-11-14 05:21:00+00	2026-11-14 05:21:00+00	2026-11-14	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5575629793916988422	5575512371766991689	f	2026-11-04 15:59:15+00	2026-11-04 16:00:29+00	2026-11-04	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7305135098423425253	4228482610569945893	f	2026-11-09 18:44:41+00	2026-11-09 18:49:10+00	2026-11-09	demo.test	/	/produits/table-ferme	6	8	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8336844627123450408	763812638882191333	f	2026-11-12 09:05:33+00	2026-11-12 09:06:04+00	2026-11-12	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2813077524382553364	8114896952653450791	f	2026-11-12 17:35:52+00	2026-11-12 17:43:12+00	2026-11-12	demo.test	/	/merci	6	7	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	860090246069210647	2384282295444640730	f	2026-11-09 23:07:29+00	2026-11-09 23:07:29+00	2026-11-10	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8528198850421166853	6433988561486492615	f	2026-11-18 11:28:35+00	2026-11-18 11:28:35+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	225884617549774276	8955754771116006738	f	2026-11-02 16:48:49+00	2026-11-02 16:53:43+00	2026-11-02	demo.test	/	/produits/lampe-atelier	4	6	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	593936379053956275	2271815510194797771	f	2026-11-03 08:53:03+00	2026-11-03 08:54:03+00	2026-11-03	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2071016035960396399	8097414507755869522	f	2026-11-05 18:37:49+00	2026-11-05 18:38:58+00	2026-11-05	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6776485506764946324	2082071504486858202	f	2026-11-15 08:23:50+00	2026-11-15 08:26:38+00	2026-11-15	demo.test	/	/panier	4	5	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4613083031622727933	64530228092651856	f	2026-11-11 10:50:29+00	2026-11-11 10:52:06+00	2026-11-11	demo.test	/	/produits/table-ferme	3	3	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	904677664966941941	3443399879712673215	f	2026-11-19 19:53:43+00	2026-11-19 19:53:43+00	2026-11-19	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7304217844373456928	8476941714896189320	f	2026-11-06 09:09:16+00	2026-11-06 09:16:52+00	2026-11-06	demo.test	/	/panier	7	9	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5611531856213764346	4792259823981107700	f	2026-11-05 01:13:39+00	2026-11-05 01:22:47+00	2026-11-05	demo.test	/	/produits	7	9	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7257983312106954016	7067445388902823711	f	2026-11-17 20:57:16+00	2026-11-17 20:57:16+00	2026-11-17	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2574540560433881088	3490593615479554111	f	2026-11-21 05:23:20+00	2026-11-21 05:23:20+00	2026-11-21	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7908783784812673967	2363300606033772549	f	2026-11-08 14:52:32+00	2026-11-08 14:52:49+00	2026-11-08	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8487816083891357103	5940250561106383233	f	2026-11-21 19:56:36+00	2026-11-21 20:00:01+00	2026-11-21	demo.test	/	/produits/lampe-atelier	4	6	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7791188913823838414	3968477676274218301	f	2026-11-13 12:28:33+00	2026-11-13 12:28:33+00	2026-11-13	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6959768574754982273	660484540135778500	f	2026-11-18 10:37:36+00	2026-11-18 10:39:09+00	2026-11-18	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3264709089589885318	8185567793226048188	f	2026-11-10 17:49:58+00	2026-11-10 17:54:59+00	2026-11-10	demo.test	/	/merci	7	9	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5415284422772474795	7280465432574115521	f	2026-11-07 12:25:53+00	2026-11-07 12:29:23+00	2026-11-07	demo.test	/	/panier	4	5	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3098682063182471633	9123966817918758051	f	2026-11-02 02:02:36+00	2026-11-02 02:05:42+00	2026-11-02	demo.test	/	/merci	6	7	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	73589809047747262	6617607376622252302	t	2026-11-04 15:48:47+00	2026-11-04 15:48:47+00	2026-11-04	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1997474469274368972	7099701955583060308	f	2026-11-22 22:57:51+00	2026-11-22 23:00:51+00	2026-11-22	demo.test	/	/produits	5	7	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7926010839859600933	556707204480553811	f	2026-11-06 14:07:26+00	2026-11-06 14:07:26+00	2026-11-06	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8421048142084184378	5635746957887490118	f	2026-11-02 10:51:05+00	2026-11-02 10:51:05+00	2026-11-02	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6249245145990517958	5638735133359903355	f	2026-11-06 19:43:51+00	2026-11-06 19:49:30+00	2026-11-06	demo.test	/	/panier	6	7	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1572578748650767583	7478268010483692622	f	2026-11-17 10:28:12+00	2026-11-17 10:30:38+00	2026-11-17	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5404432915286505733	875771957864913855	f	2026-11-07 03:46:42+00	2026-11-07 03:46:42+00	2026-11-07	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3820413679172629017	5727373575343384050	f	2026-11-05 10:22:17+00	2026-11-05 10:22:17+00	2026-11-05	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8446941851018527302	3539281571222798933	f	2026-11-05 01:13:36+00	2026-11-05 01:21:00+00	2026-11-05	demo.test	/	/panier	8	9	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5493313928186760684	8949659452042000289	f	2026-11-10 20:55:18+00	2026-11-10 20:55:18+00	2026-11-10	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3236057563687047294	4997452763374730022	f	2026-11-07 16:53:25+00	2026-11-07 16:55:42+00	2026-11-07	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3929987457061519985	2178301155999089007	f	2026-11-09 17:39:17+00	2026-11-09 17:39:17+00	2026-11-09	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	9029319376204823392	8486596106260578687	f	2026-11-11 09:13:51+00	2026-11-11 09:13:58+00	2026-11-11	demo.test	/blog/choisir-une-lampe	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3684979342152695309	9071153702980526497	t	2026-11-03 17:56:09+00	2026-11-03 17:56:09+00	2026-11-03	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6154649016534549431	675211015403910568	f	2026-11-20 04:36:25+00	2026-11-20 04:37:33+00	2026-11-20	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1578045536825895833	3082785758577967875	f	2026-11-08 14:50:03+00	2026-11-08 14:51:14+00	2026-11-08	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1219334033641406793	3729555453535939848	f	2026-11-08 05:30:38+00	2026-11-08 05:30:55+00	2026-11-08	demo.test	/	/produits	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	66176850524386746	769563469245427037	f	2026-11-19 12:38:23+00	2026-11-19 12:38:23+00	2026-11-19	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7406607408537456723	4828275967978392023	f	2026-11-07 22:49:56+00	2026-11-07 22:54:22+00	2026-11-07	demo.test	/	/produits/lampe-atelier	6	7	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7069909619453819701	7502873513696588771	f	2026-11-10 01:48:21+00	2026-11-10 01:48:21+00	2026-11-10	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3807957686535860896	5904447681822814861	f	2026-11-04 04:50:23+00	2026-11-04 04:51:49+00	2026-11-04	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5824422381484403114	1148960397140306875	f	2026-11-21 18:21:48+00	2026-11-21 18:23:02+00	2026-11-21	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6501440391028081776	8589766195335186243	f	2026-11-02 21:13:08+00	2026-11-02 21:16:21+00	2026-11-02	demo.test	/	/produits/table-ferme	3	4	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3388986882557540515	1840108621155943092	f	2026-11-11 07:35:47+00	2026-11-11 07:36:59+00	2026-11-11	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9207479710352144292	2119457860242433479	f	2026-11-10 23:29:14+00	2026-11-10 23:33:32+00	2026-11-11	demo.test	/	/produits/lampe-atelier	5	5	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1796029662883126949	5712122588817536768	f	2026-11-18 05:44:54+00	2026-11-18 05:44:54+00	2026-11-18	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3838346254397922889	3743794137999213616	f	2026-11-18 03:00:33+00	2026-11-18 03:00:45+00	2026-11-18	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2709017427351122956	6711479026419302901	f	2026-11-05 07:29:58+00	2026-11-05 07:33:20+00	2026-11-05	demo.test	/	/produits/chaise-bistrot	5	7	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	10263395122326026	3867350930728411718	f	2026-11-10 06:32:09+00	2026-11-10 06:37:17+00	2026-11-10	demo.test	/	/produits/table-ferme	4	5	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9015335230382749925	8556293780258197514	f	2026-11-18 18:06:12+00	2026-11-18 18:08:26+00	2026-11-18	demo.test	/	/produits/tapis-laine	3	3	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6920719172076586156	6617607376622252302	t	2026-11-17 02:33:28+00	2026-11-17 02:35:00+00	2026-11-17	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6476482839081323428	7377393831437900320	f	2026-11-22 14:46:44+00	2026-11-22 14:46:44+00	2026-11-22	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5801369539681144084	8585693391852064527	f	2026-11-12 05:18:55+00	2026-11-12 05:18:55+00	2026-11-12	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1627634658150329483	6862927977916027515	f	2026-11-15 22:02:17+00	2026-11-15 22:05:58+00	2026-11-15	demo.test	/	/panier	4	5	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6581759912784605350	7059734013008443024	f	2026-11-20 10:55:39+00	2026-11-20 10:56:28+00	2026-11-20	demo.test	/	/produits/lampe-atelier	3	3	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5957497203651132695	8189947292582731277	f	2026-11-21 19:49:23+00	2026-11-21 19:49:23+00	2026-11-21	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7316706911884661701	907451706001963825	f	2026-11-21 18:36:36+00	2026-11-21 18:36:36+00	2026-11-21	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1150690392866078191	9147680938727049682	f	2026-11-02 22:52:25+00	2026-11-02 22:53:51+00	2026-11-02	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5144198916113034456	5093660606404614347	f	2026-11-04 17:09:04+00	2026-11-04 17:09:40+00	2026-11-04	demo.test	/blog/entretenir-le-bois	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	425227676183092965	5620797051582371903	f	2026-11-16 11:20:24+00	2026-11-16 11:24:35+00	2026-11-16	demo.test	/	/produits/table-ferme	4	5	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8728864949674483178	5586842682652488795	f	2026-11-13 23:00:21+00	2026-11-13 23:01:41+00	2026-11-14	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3990879116703391780	7529323215108511032	f	2026-11-10 17:49:30+00	2026-11-10 17:49:30+00	2026-11-10	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4403808199800980303	7904440712495152445	f	2026-11-02 06:16:48+00	2026-11-02 06:16:48+00	2026-11-02	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7676789144995534043	9071153702980526497	t	2026-11-18 19:18:11+00	2026-11-18 19:18:55+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	114208648711404912	536582078655896591	f	2026-11-16 21:22:12+00	2026-11-16 21:23:38+00	2026-11-16	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	205781514986427379	5144876957959371992	f	2026-11-15 05:15:02+00	2026-11-15 05:15:02+00	2026-11-15	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4245334828098805297	7526836889191502803	f	2026-11-13 17:11:41+00	2026-11-13 17:14:26+00	2026-11-13	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	247166817369450530	3753509900272272299	f	2026-11-07 10:29:01+00	2026-11-07 10:29:01+00	2026-11-07	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5546944459235013198	96174775827041434	f	2026-11-02 00:35:58+00	2026-11-02 00:37:25+00	2026-11-02	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4382679679785947562	1113560383952855351	f	2026-11-17 22:07:29+00	2026-11-17 22:07:29+00	2026-11-17	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5825323209843939602	8536521327674179562	f	2026-11-18 12:37:37+00	2026-11-18 12:37:37+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2743947333403612332	8862911957224855634	f	2026-11-20 11:13:47+00	2026-11-20 11:13:47+00	2026-11-20	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7281333049479541414	3384422873592274747	f	2026-11-04 23:12:45+00	2026-11-04 23:12:45+00	2026-11-05	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1475583738644810690	9117831953310858381	f	2026-11-09 20:58:08+00	2026-11-09 21:00:44+00	2026-11-09	demo.test	/	/panier	5	6	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3876334450275449309	9181443865400795222	f	2026-11-02 14:07:13+00	2026-11-02 14:12:09+00	2026-11-02	demo.test	/	/panier	5	7	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5452755877345712606	7013691329903819060	f	2026-11-11 18:41:28+00	2026-11-11 18:42:19+00	2026-11-11	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6755960180168240818	6835917409752323785	f	2026-11-08 23:36:04+00	2026-11-08 23:36:21+00	2026-11-09	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2614735612760488033	6377640877735230039	f	2026-11-08 03:19:57+00	2026-11-08 03:21:17+00	2026-11-08	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3670150771350316579	22754855929551633	f	2026-11-13 16:21:31+00	2026-11-13 16:24:42+00	2026-11-13	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3920159922877191293	3647620095731711481	f	2026-11-04 00:45:23+00	2026-11-04 00:52:36+00	2026-11-04	demo.test	/	/produits/tapis-laine	6	8	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	645310303949460008	4458853036651509379	f	2026-11-11 07:05:51+00	2026-11-11 07:05:51+00	2026-11-11	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6671945176420243440	4475487274512011681	f	2026-11-13 19:25:04+00	2026-11-13 19:30:55+00	2026-11-13	demo.test	/	/panier	6	8	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1026918941225261246	430348320460603806	t	2026-11-03 00:27:41+00	2026-11-03 00:28:56+00	2026-11-03	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5536143822190507400	2330944443900264582	f	2026-11-12 01:36:41+00	2026-11-12 01:36:41+00	2026-11-12	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7532259810195158485	161842332624135682	f	2026-11-16 08:42:51+00	2026-11-16 08:45:00+00	2026-11-16	demo.test	/	/produits/lampe-atelier	4	4	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5737427663766309310	4362513954610602030	f	2026-11-04 09:28:08+00	2026-11-04 09:33:20+00	2026-11-04	demo.test	/	/commande	8	9	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1600830831263353873	5940250561106383233	f	2026-11-06 17:06:04+00	2026-11-06 17:06:26+00	2026-11-06	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4193122142772963088	8665866005562790636	f	2026-11-17 15:17:31+00	2026-11-17 15:17:31+00	2026-11-17	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5112967193414895671	7839596042950956679	f	2026-11-13 05:49:27+00	2026-11-13 05:51:59+00	2026-11-13	demo.test	/	/produits/lampe-atelier	3	3	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4221005550201839176	8415213359651103438	f	2026-11-12 09:38:29+00	2026-11-12 09:38:29+00	2026-11-12	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	914795149065190301	5187082757521342162	f	2026-11-22 06:47:05+00	2026-11-22 06:49:29+00	2026-11-22	demo.test	/	/produits	4	4	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3278705953105708848	5781434025465844226	f	2026-11-03 08:08:29+00	2026-11-03 08:14:05+00	2026-11-03	demo.test	/	/produits/chaise-bistrot	5	6	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5561574363098422193	4245842443827355528	f	2026-11-15 23:26:27+00	2026-11-15 23:29:44+00	2026-11-16	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6916293299150150346	3102270599083847739	f	2026-11-17 07:28:45+00	2026-11-17 07:28:45+00	2026-11-17	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2996983616152880821	272649590082326288	t	2026-11-07 04:24:44+00	2026-11-07 04:24:44+00	2026-11-07	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1726076771645704405	6818711382752235851	f	2026-11-14 03:47:36+00	2026-11-14 03:52:29+00	2026-11-14	demo.test	/	/produits	6	6	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8402987027125475459	4792259823981107700	f	2026-11-21 07:31:26+00	2026-11-21 07:33:30+00	2026-11-21	demo.test	/	/produits/chaise-bistrot	4	4	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6050944353454960047	475515101093255582	f	2026-11-03 10:38:45+00	2026-11-03 10:38:45+00	2026-11-03	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4665059912737018172	32885400156897773	f	2026-11-02 16:27:11+00	2026-11-02 16:28:29+00	2026-11-02	demo.test	/	/produits/lampe-atelier	3	3	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8925186460930205437	7377393831437900320	f	2026-11-07 04:57:13+00	2026-11-07 04:57:25+00	2026-11-07	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4934705711898564262	8617635914220938441	f	2026-11-08 20:21:47+00	2026-11-08 20:21:47+00	2026-11-08	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4310811923838580993	6617607376622252302	t	2026-11-10 14:30:56+00	2026-11-10 14:31:03+00	2026-11-10	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6233691703830997004	4767851036522776386	f	2026-11-16 01:19:36+00	2026-11-16 01:21:22+00	2026-11-16	demo.test	/	/produits/chaise-bistrot	3	3	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7595413431656694353	6448566140316693315	f	2026-11-03 20:10:46+00	2026-11-03 20:12:13+00	2026-11-03	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5090549918423037234	5712122588817536768	f	2026-11-03 23:08:09+00	2026-11-03 23:08:09+00	2026-11-04	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4435397810815020729	9014003460917845088	f	2026-11-22 09:49:48+00	2026-11-22 09:51:06+00	2026-11-22	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1565966802991926360	1805359005233521559	f	2026-11-04 19:38:48+00	2026-11-04 19:39:39+00	2026-11-04	demo.test	/	/produits/tapis-laine	3	3	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4410433730117554813	7023584167428502611	f	2026-11-10 12:44:06+00	2026-11-10 12:50:53+00	2026-11-10	demo.test	/	/commande	8	10	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2037731089896396564	4317728727728566508	f	2026-11-03 02:32:41+00	2026-11-03 02:36:14+00	2026-11-03	demo.test	/	/produits	4	4	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4084377563354956751	8021324529267653225	f	2026-11-22 16:07:06+00	2026-11-22 16:08:20+00	2026-11-22	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1075082616891054688	9071153702980526497	t	2026-11-22 21:30:41+00	2026-11-22 21:30:41+00	2026-11-22	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7364928776567766962	8097414507755869522	f	2026-11-21 01:32:23+00	2026-11-21 01:33:57+00	2026-11-21	demo.test	/	/produits/table-ferme	3	3	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6708192655057515806	8315511965523119701	f	2026-11-18 18:52:06+00	2026-11-18 18:55:43+00	2026-11-18	demo.test	/	/produits/chaise-bistrot	5	5	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8915972379981596633	8715283706086687470	f	2026-11-12 03:56:33+00	2026-11-12 03:57:10+00	2026-11-12	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8924613794185980360	5403081157650809832	f	2026-11-04 07:29:28+00	2026-11-04 07:34:13+00	2026-11-04	demo.test	/	/panier	5	7	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5785622455849804586	755249811276290038	f	2026-11-06 14:37:23+00	2026-11-06 14:40:55+00	2026-11-06	demo.test	/	/produits/chaise-bistrot	5	5	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8478573346722084844	430348320460603806	t	2026-11-08 04:21:56+00	2026-11-08 04:21:56+00	2026-11-08	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2189836130303962229	5643783222515405610	f	2026-11-15 07:36:51+00	2026-11-15 07:39:22+00	2026-11-15	demo.test	/	/produits/tapis-laine	3	3	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1887220239955778619	8626999827855031699	f	2026-11-14 09:42:38+00	2026-11-14 09:43:44+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	116239161804307446	2631998970069528562	f	2026-11-06 02:25:23+00	2026-11-06 02:28:32+00	2026-11-06	demo.test	/	/commande	5	6	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2633971691841893447	7607143505769334205	f	2026-11-20 16:37:54+00	2026-11-20 16:42:12+00	2026-11-20	demo.test	/	/produits/lampe-atelier	4	5	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8990924637989030346	9071153702980526497	t	2026-11-12 21:23:50+00	2026-11-12 21:23:50+00	2026-11-12	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2718984433185476230	8815927075081540194	f	2026-11-13 09:14:06+00	2026-11-13 09:16:23+00	2026-11-13	demo.test	/	/panier	4	5	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8007394852787511270	430348320460603806	t	2026-11-19 01:58:58+00	2026-11-19 02:01:00+00	2026-11-19	demo.test	/	/produits	4	4	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6870233028578555990	1495857736300042436	f	2026-11-11 13:21:30+00	2026-11-11 13:21:30+00	2026-11-11	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7754154333559241414	2457583453353314490	f	2026-11-16 03:56:04+00	2026-11-16 03:56:04+00	2026-11-16	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1282569924475535220	272649590082326288	t	2026-11-03 03:15:54+00	2026-11-03 03:17:51+00	2026-11-03	demo.test	/	/produits/table-ferme	3	3	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6461802931156125886	7433674388416931509	f	2026-11-18 15:15:19+00	2026-11-18 15:15:29+00	2026-11-18	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6312422095635361298	311335503211501883	f	2026-11-08 19:16:18+00	2026-11-08 19:16:18+00	2026-11-08	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3235813386697672027	4894064554960773653	f	2026-11-08 13:41:43+00	2026-11-08 13:42:31+00	2026-11-08	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6775362292625319169	9071153702980526497	t	2026-11-09 03:14:14+00	2026-11-09 03:14:14+00	2026-11-09	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4545971092398866863	6440309848465728115	f	2026-11-07 13:27:19+00	2026-11-07 13:28:04+00	2026-11-07	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7865862785550314233	3934541932252439079	f	2026-11-03 20:43:48+00	2026-11-03 20:48:56+00	2026-11-03	demo.test	/	/produits	5	6	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3041912219471627776	1416325918736055002	f	2026-11-03 12:16:50+00	2026-11-03 12:20:29+00	2026-11-03	demo.test	/	/produits/table-ferme	5	6	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8836993991338688009	6219216212648400774	f	2026-11-05 15:43:25+00	2026-11-05 15:43:25+00	2026-11-05	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	890525370028614080	7754263910607584820	f	2026-11-15 20:07:03+00	2026-11-15 20:07:03+00	2026-11-15	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5564805187655531239	7972066723342110590	f	2026-11-09 05:24:39+00	2026-11-09 05:25:26+00	2026-11-09	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9137339170023793263	7429040917106347137	f	2026-11-14 03:31:26+00	2026-11-14 03:32:32+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5956788010057735596	556707204480553811	f	2026-11-21 07:56:46+00	2026-11-21 07:56:46+00	2026-11-21	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6418394753815621781	6003327316689101437	f	2026-11-14 08:33:30+00	2026-11-14 08:34:01+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6381892751683339870	2018245003364941182	f	2026-11-08 02:41:00+00	2026-11-08 02:41:00+00	2026-11-08	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5515717100220991572	7303579001356926906	f	2026-11-14 07:22:01+00	2026-11-14 07:24:40+00	2026-11-14	demo.test	/	/produits/lampe-atelier	3	4	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4418401468820930489	6372079417921901198	f	2026-11-13 16:57:38+00	2026-11-13 17:00:56+00	2026-11-13	demo.test	/	/panier	5	7	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5405673137760786940	4583241365217357851	f	2026-11-19 21:21:54+00	2026-11-19 21:23:27+00	2026-11-19	demo.test	/	/produits/tapis-laine	3	3	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1041652731206025731	4317728727728566508	f	2026-11-18 21:25:58+00	2026-11-18 21:27:19+00	2026-11-18	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3665747917335304074	8536521327674179562	f	2026-11-02 08:48:55+00	2026-11-02 08:48:55+00	2026-11-02	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1023563859172707528	9014003460917845088	f	2026-11-07 01:36:43+00	2026-11-07 01:37:25+00	2026-11-07	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6608157650804216971	619966136288009667	f	2026-11-02 18:49:55+00	2026-11-02 18:50:42+00	2026-11-02	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7830223684060978680	7161022003241055471	f	2026-11-06 20:20:19+00	2026-11-06 20:24:41+00	2026-11-06	demo.test	/	/produits/lampe-atelier	5	5	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	9103433188878654369	430348320460603806	t	2026-11-05 01:00:06+00	2026-11-05 01:05:21+00	2026-11-05	demo.test	/	/panier	7	8	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	871014808120265860	2084415447107813653	f	2026-11-11 23:41:20+00	2026-11-11 23:42:50+00	2026-11-12	demo.test	/	/produits	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7035472512789475761	5863459216685742474	f	2026-11-08 08:23:43+00	2026-11-08 08:23:43+00	2026-11-08	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	841022638105595972	8175023649091372210	f	2026-11-12 21:16:10+00	2026-11-12 21:16:10+00	2026-11-12	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5488908242730510533	429519762465589883	f	2026-11-14 20:20:43+00	2026-11-14 20:20:43+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6837590951493314479	5303941011377334028	f	2026-11-09 20:34:00+00	2026-11-09 20:38:50+00	2026-11-09	demo.test	/	/panier	5	6	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4021868188925204265	6986244073858803329	f	2026-11-22 08:52:45+00	2026-11-22 08:54:56+00	2026-11-22	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5057676605258440910	7760241663348146595	f	2026-11-19 21:40:44+00	2026-11-19 21:43:26+00	2026-11-19	demo.test	/	/produits/table-ferme	3	4	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2662647500700115031	4828275967978392023	f	2026-11-22 17:39:00+00	2026-11-22 17:46:10+00	2026-11-22	demo.test	/	/merci	8	9	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4331446103936729331	5003670489111512455	f	2026-11-15 21:11:06+00	2026-11-15 21:11:06+00	2026-11-15	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8477408133560210989	2898278600972352560	f	2026-11-16 08:06:39+00	2026-11-16 08:06:39+00	2026-11-16	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3690906939449093661	65871706946051770	f	2026-11-02 11:21:55+00	2026-11-02 11:21:55+00	2026-11-02	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	898394365625204621	7099701955583060308	f	2026-11-07 00:12:09+00	2026-11-07 00:12:09+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5515736460147191165	1987219308835530342	f	2026-11-16 20:27:08+00	2026-11-16 20:34:52+00	2026-11-16	demo.test	/	/merci	9	10	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	645779020568973448	1330758925496461318	f	2026-11-20 13:21:39+00	2026-11-20 13:24:28+00	2026-11-20	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5397009909248189244	344574788120693066	f	2026-11-21 21:28:13+00	2026-11-21 21:30:10+00	2026-11-21	demo.test	/	/produits/lampe-atelier	3	3	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3098188153016514596	7167538608792676684	f	2026-11-21 22:59:43+00	2026-11-21 23:00:17+00	2026-11-21	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	265636333640588048	272649590082326288	t	2026-11-22 17:37:53+00	2026-11-22 17:47:22+00	2026-11-22	demo.test	/	/merci	10	11	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2428552333363362761	1435919916500217361	f	2026-11-17 23:52:55+00	2026-11-17 23:53:00+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2494579207626147915	5973147598781208730	f	2026-11-16 11:54:29+00	2026-11-16 11:54:29+00	2026-11-16	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5042920931810672805	3789354265522306358	f	2026-11-13 01:14:00+00	2026-11-13 01:19:03+00	2026-11-13	demo.test	/	/merci	7	8	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6680867517804367018	5781434025465844226	f	2026-11-19 14:08:59+00	2026-11-19 14:11:07+00	2026-11-19	demo.test	/	/produits/lampe-atelier	3	3	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4193753167491285615	907451706001963825	f	2026-11-05 23:13:36+00	2026-11-05 23:21:06+00	2026-11-06	demo.test	/	/merci	10	11	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5225384948468371532	2202016184670128785	f	2026-11-11 04:06:10+00	2026-11-11 04:07:20+00	2026-11-11	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5932616746367792953	7726879377662122185	f	2026-11-08 04:26:06+00	2026-11-08 04:28:38+00	2026-11-08	demo.test	/	/produits	5	5	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4985875355601253741	818020615124319724	f	2026-11-11 10:17:12+00	2026-11-11 10:21:16+00	2026-11-11	demo.test	/	/commande	5	6	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1208554831639496962	5985198000866945888	f	2026-11-15 19:49:26+00	2026-11-15 19:49:26+00	2026-11-15	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5680812265241801555	5193594794956265268	f	2026-11-12 13:48:21+00	2026-11-12 13:50:02+00	2026-11-12	demo.test	/	/produits/chaise-bistrot	4	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1399155879283281675	8933587624478359050	f	2026-11-10 11:23:26+00	2026-11-10 11:24:44+00	2026-11-10	demo.test	/	/produits/tapis-laine	3	3	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	865181058005579209	1554809784674426033	f	2026-11-18 15:19:18+00	2026-11-18 15:19:18+00	2026-11-18	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	308019679995791606	103308645687380466	f	2026-11-15 03:44:59+00	2026-11-15 03:46:22+00	2026-11-15	demo.test	/blog/entretenir-le-bois	/produits	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7423016910485122446	6249500356814652827	f	2026-11-21 09:17:54+00	2026-11-21 09:18:49+00	2026-11-21	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4069639328693954504	5791586709723804404	f	2026-11-11 01:32:53+00	2026-11-11 01:33:41+00	2026-11-11	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8889701195393309152	8476941714896189320	f	2026-11-22 15:39:07+00	2026-11-22 15:40:20+00	2026-11-22	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8861548932282105906	746914651488005896	f	2026-11-15 06:27:10+00	2026-11-15 06:29:37+00	2026-11-15	demo.test	/	/produits/tapis-laine	5	5	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	405809799732346093	4420154011223594016	f	2026-11-07 02:57:45+00	2026-11-07 03:00:02+00	2026-11-07	demo.test	/	/produits/table-ferme	3	3	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	605027239274154457	6516661177528617715	f	2026-11-12 05:20:25+00	2026-11-12 05:20:25+00	2026-11-12	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	104942062629206542	5093660606404614347	f	2026-11-20 09:36:05+00	2026-11-20 09:37:08+00	2026-11-20	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7811745216458855043	3304693341248349842	f	2026-11-10 23:23:47+00	2026-11-10 23:24:28+00	2026-11-11	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8729481751498945122	6617607376622252302	t	2026-11-11 02:21:18+00	2026-11-11 02:21:18+00	2026-11-11	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5382702002987453457	5978332232872696641	f	2026-11-21 18:42:43+00	2026-11-21 18:43:38+00	2026-11-21	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5820583829096241688	9071153702980526497	t	2026-11-20 01:54:26+00	2026-11-20 01:56:03+00	2026-11-20	demo.test	/	/produits/table-ferme	3	3	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1982022744915150305	7842605789639273603	f	2026-11-12 03:52:42+00	2026-11-12 03:52:42+00	2026-11-12	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	689250062558499555	1571983406752005597	f	2026-11-16 18:50:58+00	2026-11-16 18:50:58+00	2026-11-16	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5387265294101083451	7956843900537385600	f	2026-11-16 15:13:48+00	2026-11-16 15:14:30+00	2026-11-16	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8284804915500124498	4836193036126648697	f	2026-11-13 21:29:11+00	2026-11-13 21:29:11+00	2026-11-13	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7503981717931685464	9071558421753083795	f	2026-11-21 22:20:47+00	2026-11-21 22:25:24+00	2026-11-21	demo.test	/	/produits/tapis-laine	6	6	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4731044562365700749	3490593615479554111	f	2026-11-05 19:11:31+00	2026-11-05 19:11:31+00	2026-11-05	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3193821597600855653	1554809784674426033	f	2026-11-02 17:09:35+00	2026-11-02 17:09:35+00	2026-11-02	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8850358598530748512	5403081157650809832	f	2026-11-19 19:07:56+00	2026-11-19 19:08:24+00	2026-11-19	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8843500116692689741	985490329257708367	f	2026-11-13 04:26:21+00	2026-11-13 04:27:34+00	2026-11-13	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3565605270550501511	6874052263670996173	f	2026-11-08 02:27:57+00	2026-11-08 02:28:11+00	2026-11-08	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	827637341295405139	6671139780141621901	f	2026-11-08 07:12:32+00	2026-11-08 07:13:19+00	2026-11-08	demo.test	/	/produits	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4625272833818056968	1971695824050700431	f	2026-11-16 14:25:34+00	2026-11-16 14:26:51+00	2026-11-16	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	9171193620910264735	5657688430706574519	f	2026-11-17 22:50:50+00	2026-11-17 22:56:12+00	2026-11-17	demo.test	/	/commande	8	9	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2301534751827791851	1218801492294251717	f	2026-11-12 03:09:13+00	2026-11-12 03:09:13+00	2026-11-12	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2412490032325231153	4637917552588325495	f	2026-11-12 12:57:49+00	2026-11-12 12:58:07+00	2026-11-12	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6630860337458551467	3108907299282245606	f	2026-11-06 20:56:32+00	2026-11-06 21:02:31+00	2026-11-06	demo.test	/	/merci	7	8	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5971622891944645619	7087622133135876516	f	2026-11-05 10:38:57+00	2026-11-05 10:40:39+00	2026-11-05	demo.test	/	/produits/chaise-bistrot	3	3	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5920616483945308538	4392339419699288429	f	2026-11-19 22:00:18+00	2026-11-19 22:04:00+00	2026-11-19	demo.test	/	/produits	7	7	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1818398421990049768	5187082757521342162	f	2026-11-07 17:56:09+00	2026-11-07 18:00:17+00	2026-11-07	demo.test	/	/merci	7	8	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3365111323268650885	8672066002432765524	f	2026-11-11 05:56:46+00	2026-11-11 05:57:22+00	2026-11-11	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	9073223219625225859	4248030747521328574	f	2026-11-10 12:27:01+00	2026-11-10 12:27:12+00	2026-11-10	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	568806527516850214	769563469245427037	f	2026-11-03 04:47:44+00	2026-11-03 04:52:31+00	2026-11-03	demo.test	/	/panier	6	7	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4785630851763836068	4362513954610602030	f	2026-11-19 15:30:45+00	2026-11-19 15:32:17+00	2026-11-19	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	546299615371347917	2619040754321791281	f	2026-11-13 20:20:12+00	2026-11-13 20:21:37+00	2026-11-13	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	322293817174120790	8920574328244728762	t	2026-11-15 04:00:25+00	2026-11-15 04:00:25+00	2026-11-15	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2431512758224972345	4859751122521704863	f	2026-11-13 22:11:06+00	2026-11-13 22:15:58+00	2026-11-13	demo.test	/	/produits/chaise-bistrot	6	8	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5727953362046137315	1633180703795194400	f	2026-11-11 07:57:45+00	2026-11-11 07:58:04+00	2026-11-11	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2099154968159465320	1665221626388910176	f	2026-11-22 09:57:59+00	2026-11-22 09:58:19+00	2026-11-22	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1664064912264882547	6219216212648400774	f	2026-11-21 04:56:39+00	2026-11-21 05:00:51+00	2026-11-21	demo.test	/	/produits/lampe-atelier	5	5	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1120426825839224099	5776292999431836321	f	2026-11-06 14:16:16+00	2026-11-06 14:19:35+00	2026-11-06	demo.test	/	/produits/lampe-atelier	5	5	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6608119254674448384	820289167234158520	f	2026-11-22 19:06:56+00	2026-11-22 19:06:56+00	2026-11-22	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5166417452331164953	8920574328244728762	t	2026-11-07 01:49:08+00	2026-11-07 01:50:05+00	2026-11-07	demo.test	/blog/choisir-une-lampe	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5296362533026045765	475515101093255582	f	2026-11-18 03:56:33+00	2026-11-18 04:03:20+00	2026-11-18	demo.test	/	/panier	8	10	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7970477307561569095	6363794783972361079	f	2026-11-13 18:01:33+00	2026-11-13 18:04:22+00	2026-11-13	demo.test	/	/produits	4	5	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4119899728711948248	96174775827041434	f	2026-11-17 15:03:24+00	2026-11-17 15:05:08+00	2026-11-17	demo.test	/	/produits/chaise-bistrot	3	3	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5552962631262375927	4671808903678749481	f	2026-11-06 21:21:53+00	2026-11-06 21:25:29+00	2026-11-06	demo.test	/	/produits	4	5	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4795977260373679006	5735183923532709303	f	2026-11-09 23:41:19+00	2026-11-09 23:41:58+00	2026-11-10	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8413068995053411470	8711854688416935625	f	2026-11-15 03:21:10+00	2026-11-15 03:29:13+00	2026-11-15	demo.test	/	/commande	8	9	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2355412065889680340	7087553825128214868	f	2026-11-08 15:44:34+00	2026-11-08 15:44:34+00	2026-11-08	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7973850293573043755	5594006346020053534	f	2026-11-07 19:26:45+00	2026-11-07 19:33:21+00	2026-11-07	demo.test	/	/merci	8	10	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8607017915315736925	2970939608342846227	f	2026-11-08 13:22:12+00	2026-11-08 13:22:12+00	2026-11-08	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2441203152994564132	464344498112914721	f	2026-11-11 12:51:09+00	2026-11-11 12:51:14+00	2026-11-11	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	9062130183025193201	5002469135842148894	f	2026-11-08 03:00:42+00	2026-11-08 03:00:42+00	2026-11-08	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2395387154859236556	6433988561486492615	f	2026-11-02 11:31:53+00	2026-11-02 11:37:13+00	2026-11-02	demo.test	/	/produits/tapis-laine	5	6	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	525843853229620011	7607143505769334205	f	2026-11-04 23:48:27+00	2026-11-04 23:48:27+00	2026-11-05	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4370815701028320083	829533408167196286	f	2026-11-14 14:40:35+00	2026-11-14 14:40:35+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7696440703220602345	3384422873592274747	f	2026-11-19 09:41:09+00	2026-11-19 09:44:04+00	2026-11-19	demo.test	/	/produits	5	5	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	9212994279278061744	8390077662785290484	f	2026-11-19 20:29:49+00	2026-11-19 20:31:11+00	2026-11-19	demo.test	/	/produits/table-ferme	3	3	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3439223627188069832	6617607376622252302	t	2026-11-06 15:57:46+00	2026-11-06 15:57:46+00	2026-11-06	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3094567347924462185	5289300090387675810	f	2026-11-10 00:35:45+00	2026-11-10 00:35:45+00	2026-11-10	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9004496497629427340	1564449151994455753	f	2026-11-02 17:57:43+00	2026-11-02 17:57:43+00	2026-11-02	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1197982306524009776	980321007183617402	f	2026-11-07 21:59:27+00	2026-11-07 22:00:56+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/produits	2	2	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5457657444435494720	8306785244919332893	f	2026-11-09 10:56:21+00	2026-11-09 10:56:21+00	2026-11-09	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8260521165424765246	2763291698643986485	f	2026-11-22 05:18:57+00	2026-11-22 05:24:25+00	2026-11-22	demo.test	/	/commande	6	8	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3815921603948983011	9071558421753083795	f	2026-11-06 19:16:02+00	2026-11-06 19:20:00+00	2026-11-06	demo.test	/	/commande	5	6	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7167316460674927287	8286747764446364094	f	2026-11-12 23:10:20+00	2026-11-12 23:10:20+00	2026-11-13	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1126345853835165878	8524813118852042358	f	2026-11-17 13:32:31+00	2026-11-17 13:32:47+00	2026-11-17	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1329999432105092234	8793559086481689952	f	2026-11-12 10:28:50+00	2026-11-12 10:30:31+00	2026-11-12	demo.test	/	/produits/lampe-atelier	3	3	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1594526873695618132	6617607376622252302	t	2026-11-19 07:13:54+00	2026-11-19 07:13:54+00	2026-11-19	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7569102905176250141	6249500356814652827	f	2026-11-06 20:46:41+00	2026-11-06 20:46:41+00	2026-11-06	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5090324178535997573	3443399879712673215	f	2026-11-03 04:22:41+00	2026-11-03 04:22:41+00	2026-11-03	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8704825911188709288	3226276464858525662	f	2026-11-09 08:32:09+00	2026-11-09 08:33:16+00	2026-11-09	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7414930576803411283	6617607376622252302	t	2026-11-13 16:16:20+00	2026-11-13 16:23:37+00	2026-11-13	demo.test	/	/panier	7	8	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8831126330665116985	7490142366060606459	f	2026-11-14 08:30:08+00	2026-11-14 08:35:42+00	2026-11-14	demo.test	/	/commande	6	7	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3869739449946915023	7089517331173918887	f	2026-11-20 06:05:20+00	2026-11-20 06:10:08+00	2026-11-20	demo.test	/	/produits	5	5	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4783260451752493285	8280802200780950179	f	2026-11-19 08:40:31+00	2026-11-19 08:40:59+00	2026-11-19	demo.test	/	/produits/lampe-atelier	3	3	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8281680153233673377	1564449151994455753	f	2026-11-18 05:20:06+00	2026-11-18 05:20:54+00	2026-11-18	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1395829590370048411	2057174506364577923	f	2026-11-09 06:45:38+00	2026-11-09 06:45:38+00	2026-11-09	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7232406325103972311	7512381313375367570	f	2026-11-07 15:04:22+00	2026-11-07 15:05:56+00	2026-11-07	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2528932597712231827	430348320460603806	t	2026-11-18 13:01:10+00	2026-11-18 13:01:10+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6078653584318431897	430348320460603806	t	2026-11-12 22:23:14+00	2026-11-12 22:23:14+00	2026-11-12	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8836114762036535961	2360643356253051619	f	2026-11-15 20:54:15+00	2026-11-15 20:54:15+00	2026-11-15	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6279647155655353431	4222914137611763220	f	2026-11-04 08:19:30+00	2026-11-04 08:24:44+00	2026-11-04	demo.test	/	/panier	6	7	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7697575525317647187	5739995684171405033	f	2026-11-03 06:11:49+00	2026-11-03 06:13:07+00	2026-11-03	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2074841397929330978	1036925860096460240	f	2026-11-11 17:58:00+00	2026-11-11 18:02:37+00	2026-11-11	demo.test	/	/produits/lampe-atelier	6	7	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6570884505847711337	5978332232872696641	f	2026-11-05 06:44:15+00	2026-11-05 06:45:14+00	2026-11-05	demo.test	/blog/entretenir-le-bois	/produits	2	2	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1955506823524708185	7167538608792676684	f	2026-11-05 22:27:42+00	2026-11-05 22:28:47+00	2026-11-05	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7180576079942714869	2926606892693508616	f	2026-11-05 14:05:59+00	2026-11-05 14:06:13+00	2026-11-05	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3861015417623245534	8176796214437331595	f	2026-11-04 07:36:00+00	2026-11-04 07:39:51+00	2026-11-04	demo.test	/	/produits/table-ferme	4	4	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9055863148218601080	469936003754544987	f	2026-11-12 01:51:15+00	2026-11-12 01:51:43+00	2026-11-12	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2737390493032712739	5000329884033495694	f	2026-11-02 07:20:52+00	2026-11-02 07:26:05+00	2026-11-02	demo.test	/	/commande	7	8	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6078297972190810022	7156399462629254177	f	2026-11-14 23:48:39+00	2026-11-14 23:48:39+00	2026-11-15	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	209993719354173712	9071153702980526497	t	2026-11-14 16:33:19+00	2026-11-14 16:37:21+00	2026-11-14	demo.test	/	/panier	5	6	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7332416159440934135	8409604265068808533	f	2026-11-22 18:52:04+00	2026-11-22 18:54:16+00	2026-11-22	demo.test	/	/produits/chaise-bistrot	5	6	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	335278014133747814	6558852910483354103	f	2026-11-20 06:28:16+00	2026-11-20 06:28:16+00	2026-11-20	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6694630757999886609	4392339419699288429	f	2026-11-04 06:20:16+00	2026-11-04 06:22:16+00	2026-11-04	demo.test	/	/produits/chaise-bistrot	3	3	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1444831577254247528	6342014686031036848	f	2026-11-15 11:03:56+00	2026-11-15 11:03:56+00	2026-11-15	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4806530438463600482	5635746957887490118	f	2026-11-18 09:48:21+00	2026-11-18 09:58:04+00	2026-11-18	demo.test	/	/merci	10	12	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5910108863396094000	6711479026419302901	f	2026-11-20 16:50:20+00	2026-11-20 16:51:15+00	2026-11-20	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	543504401421266391	7660888184330871961	f	2026-11-15 18:37:08+00	2026-11-15 18:37:08+00	2026-11-15	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3339289504141954957	660484540135778500	f	2026-11-02 04:20:30+00	2026-11-02 04:28:33+00	2026-11-02	demo.test	/	/merci	9	12	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	945746893821969516	1631735652674300326	f	2026-11-03 23:16:59+00	2026-11-03 23:23:51+00	2026-11-04	demo.test	/	/panier	8	10	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1463235116771291614	6564913644927433603	f	2026-11-10 03:12:57+00	2026-11-10 03:12:57+00	2026-11-10	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1877173975919364729	4470470328819737776	f	2026-11-15 19:44:21+00	2026-11-15 19:44:38+00	2026-11-15	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7821448629700687387	4158680220279550145	f	2026-11-14 00:52:30+00	2026-11-14 00:56:51+00	2026-11-14	demo.test	/	/panier	7	8	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6552423768108994172	2641903624954172590	f	2026-11-16 12:36:05+00	2026-11-16 12:37:24+00	2026-11-16	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2302875821815035552	7087622133135876516	f	2026-11-21 06:00:45+00	2026-11-21 06:04:06+00	2026-11-21	demo.test	/	/produits/table-ferme	3	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7376620206689415756	8920574328244728762	t	2026-11-19 04:11:54+00	2026-11-19 04:12:07+00	2026-11-19	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6275373335885639154	4222914137611763220	f	2026-11-20 08:29:31+00	2026-11-20 08:29:52+00	2026-11-20	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7118036245158541218	6360955516275488896	f	2026-11-07 14:16:22+00	2026-11-07 14:17:10+00	2026-11-07	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7477943283793728005	755249811276290038	f	2026-11-21 03:42:55+00	2026-11-21 03:42:55+00	2026-11-21	demo.test	/	/	1	1	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	694080416242406202	4217232372495062293	f	2026-11-11 20:51:00+00	2026-11-11 20:52:29+00	2026-11-11	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1870045567790172290	4471377257394256914	f	2026-11-17 21:23:50+00	2026-11-17 21:24:13+00	2026-11-17	demo.test	/	/produits	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1375893913759914512	1548331920268562583	f	2026-11-08 18:22:18+00	2026-11-08 18:22:18+00	2026-11-08	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8033203697014864143	6792232339074989471	f	2026-11-16 14:08:21+00	2026-11-16 14:09:15+00	2026-11-16	demo.test	/	/produits/table-ferme	3	4	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4774342633741445991	5739995684171405033	f	2026-11-19 13:19:03+00	2026-11-19 13:19:03+00	2026-11-19	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3394490299709833947	6617607376622252302	t	2026-11-02 17:54:29+00	2026-11-02 17:58:21+00	2026-11-02	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6957735605572976278	272649590082326288	t	2026-11-11 23:48:58+00	2026-11-11 23:51:12+00	2026-11-12	demo.test	/	/produits/tapis-laine	4	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7845743634058899589	5860057776485091088	f	2026-11-21 07:16:31+00	2026-11-21 07:16:31+00	2026-11-21	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5356426917978329765	6807992960833952510	f	2026-11-13 08:53:23+00	2026-11-13 08:54:39+00	2026-11-13	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	4890421134159077913	6480169986798436058	f	2026-11-16 18:18:31+00	2026-11-16 18:22:45+00	2026-11-16	demo.test	/	/produits/table-ferme	5	5	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4481411614258862264	430348320460603806	t	2026-11-07 00:26:19+00	2026-11-07 00:29:33+00	2026-11-07	demo.test	/	/produits	5	5	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	893540666917218369	4392484688342228515	f	2026-11-14 00:54:46+00	2026-11-14 00:55:11+00	2026-11-14	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8268061409428097410	3748003198426487123	f	2026-11-12 08:08:01+00	2026-11-12 08:09:35+00	2026-11-12	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3221727009514877282	7076311118382508680	f	2026-11-11 07:07:10+00	2026-11-11 07:10:57+00	2026-11-11	demo.test	/	/produits	4	5	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	9077045288120277327	3993609687691354148	f	2026-11-03 02:22:21+00	2026-11-03 02:22:21+00	2026-11-03	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2592760480759416391	3993609687691354148	f	2026-11-18 08:41:55+00	2026-11-18 08:41:55+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4060913015534442522	8196421285836071592	f	2026-11-15 06:52:06+00	2026-11-15 06:56:33+00	2026-11-15	demo.test	/	/panier	5	7	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2319938160585648492	5161505179405707506	f	2026-11-08 13:30:20+00	2026-11-08 13:30:20+00	2026-11-08	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7055817240028083075	3102270599083847739	f	2026-11-02 00:53:37+00	2026-11-02 00:53:55+00	2026-11-02	demo.test	/	/produits/table-ferme	3	3	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3511035894082781821	9194400107443490636	f	2026-11-14 22:13:54+00	2026-11-14 22:13:54+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9201371443089560290	4017821743670020389	f	2026-11-17 13:05:01+00	2026-11-17 13:06:46+00	2026-11-17	demo.test	/	/produits	6	6	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1832774106197764767	3504757399658091679	f	2026-11-04 00:10:13+00	2026-11-04 00:10:13+00	2026-11-04	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3781557479236243478	5771075740409586184	f	2026-11-08 03:49:02+00	2026-11-08 03:49:02+00	2026-11-08	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3894083296383491043	6622815908862368962	f	2026-11-24 10:00:00+00	2026-11-24 10:01:10+00	2026-11-24	demo.test	/telechargements	/merci	2	8	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	4449278333182031178	6329020273553509111	f	2026-11-15 06:44:44+00	2026-11-15 06:46:02+00	2026-11-15	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2842131727909421505	305167955852606436	f	2026-11-14 00:14:20+00	2026-11-14 00:14:20+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5421798589644048121	2838142685700502428	f	2026-11-09 18:08:31+00	2026-11-09 18:08:50+00	2026-11-09	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4187884416930682478	842561089823448446	f	2026-11-20 19:44:11+00	2026-11-20 19:44:11+00	2026-11-20	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1528863565829626880	7059734013008443024	f	2026-11-04 14:44:00+00	2026-11-04 14:44:55+00	2026-11-04	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9062457871466690627	1506832234720800414	f	2026-11-12 09:08:46+00	2026-11-12 09:08:46+00	2026-11-12	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4844930174014069812	4385916997930633343	f	2026-11-08 06:02:41+00	2026-11-08 06:07:58+00	2026-11-08	demo.test	/	/merci	8	9	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	7971890880301020473	6115123921643243160	f	2026-11-22 17:23:55+00	2026-11-22 17:29:25+00	2026-11-22	demo.test	/	/produits/tapis-laine	5	6	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7672332676676253119	9071153702980526497	t	2026-11-05 01:10:27+00	2026-11-05 01:11:07+00	2026-11-05	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2647733495557062716	7433674388416931509	f	2026-11-03 17:51:20+00	2026-11-03 17:53:50+00	2026-11-03	demo.test	/	/produits/table-ferme	3	3	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3507296057923889669	8189947292582731277	f	2026-11-06 06:39:23+00	2026-11-06 06:40:40+00	2026-11-06	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5873344156774057233	1914405426303545471	f	2026-11-10 11:22:17+00	2026-11-10 11:22:17+00	2026-11-10	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	121328707729037193	8572223065112819827	f	2026-11-13 05:51:29+00	2026-11-13 05:56:07+00	2026-11-13	demo.test	/	/commande	6	7	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3051243599605247436	8121524319529930110	f	2026-11-11 07:01:43+00	2026-11-11 07:01:43+00	2026-11-11	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3955306328282612607	3592962008882685891	f	2026-11-21 04:36:08+00	2026-11-21 04:41:02+00	2026-11-21	demo.test	/	/produits/lampe-atelier	5	6	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1654805726007570797	6617607376622252302	t	2026-11-22 22:13:05+00	2026-11-22 22:18:12+00	2026-11-22	demo.test	/	/panier	6	7	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6721338224027946494	1631735652674300326	f	2026-11-19 07:40:21+00	2026-11-19 07:40:21+00	2026-11-19	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3986187610890530971	3451842557558153931	f	2026-11-09 10:55:02+00	2026-11-09 10:56:34+00	2026-11-09	demo.test	/	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1144708591020037438	5860057776485091088	f	2026-11-05 15:21:59+00	2026-11-05 15:23:19+00	2026-11-05	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6247009163130884152	5262607163706349623	f	2026-11-12 17:24:29+00	2026-11-12 17:25:58+00	2026-11-12	demo.test	/	/produits	4	4	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7707867281698224393	509125167404091750	f	2026-11-14 23:41:04+00	2026-11-14 23:44:06+00	2026-11-15	demo.test	/	/produits/chaise-bistrot	5	5	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5379601394469025345	7252531601270741461	f	2026-11-10 09:54:31+00	2026-11-10 09:54:31+00	2026-11-10	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5358594898691811354	5676349009200025160	f	2026-11-10 09:11:20+00	2026-11-10 09:11:20+00	2026-11-10	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7877937595405269086	7460140622357074531	f	2026-11-13 08:21:25+00	2026-11-13 08:22:05+00	2026-11-13	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5204487011888622578	1113650107330992043	f	2026-11-07 17:30:57+00	2026-11-07 17:31:56+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2678742108261909924	5776292999431836321	f	2026-11-21 05:44:38+00	2026-11-21 05:47:07+00	2026-11-21	demo.test	/	/produits/chaise-bistrot	3	3	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	56522120757010714	272649590082326288	t	2026-11-14 04:33:58+00	2026-11-14 04:33:58+00	2026-11-14	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2226088304824795008	1489342364576618434	f	2026-11-09 09:12:55+00	2026-11-09 09:15:36+00	2026-11-09	demo.test	/	/panier	5	6	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6982090349907867457	6145498903154274096	f	2026-11-06 23:36:31+00	2026-11-06 23:37:24+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6942364904980646533	7322317779265340678	f	2026-11-20 17:57:05+00	2026-11-20 17:59:30+00	2026-11-20	demo.test	/	/produits	4	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4747146590593361177	875771957864913855	f	2026-11-22 06:20:35+00	2026-11-22 06:21:40+00	2026-11-22	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3760515932179088157	4715008275400031719	f	2026-11-07 01:25:17+00	2026-11-07 01:25:17+00	2026-11-07	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6440087851555574841	4470925707723267290	f	2026-11-15 22:53:40+00	2026-11-15 22:56:36+00	2026-11-15	demo.test	/	/panier	4	5	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1754043601288103353	430348320460603806	t	2026-11-21 01:17:49+00	2026-11-21 01:18:20+00	2026-11-21	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1200273293004752924	5638735133359903355	f	2026-11-22 21:02:09+00	2026-11-22 21:02:43+00	2026-11-22	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6479440762709495847	8920574328244728762	t	2026-11-21 06:02:21+00	2026-11-21 06:02:21+00	2026-11-21	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1709705847459570102	4956655969350842210	f	2026-11-15 07:19:48+00	2026-11-15 07:20:52+00	2026-11-15	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8728136406545454623	6276154092434177420	f	2026-11-12 10:56:25+00	2026-11-12 10:58:46+00	2026-11-12	demo.test	/	/produits/chaise-bistrot	4	4	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2602561812998670729	8920574328244728762	t	2026-11-02 17:31:50+00	2026-11-02 17:31:50+00	2026-11-02	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3082754132762187961	7998436537175895147	f	2026-11-08 14:37:12+00	2026-11-08 14:41:50+00	2026-11-08	demo.test	/	/produits/lampe-atelier	6	7	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2917513417088122679	430348320460603806	t	2026-11-14 19:02:03+00	2026-11-14 19:02:03+00	2026-11-14	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	6887927194132189276	6354090812372468456	f	2026-11-12 22:18:36+00	2026-11-12 22:18:36+00	2026-11-12	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	152916600861822412	5906168594740740830	f	2026-11-17 07:51:50+00	2026-11-17 07:51:50+00	2026-11-17	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5853767282410491002	9147680938727049682	f	2026-11-17 14:56:19+00	2026-11-17 14:56:34+00	2026-11-17	demo.test	/blog/entretenir-le-bois	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8228563597235915908	6145498903154274096	f	2026-11-21 04:15:24+00	2026-11-21 04:18:13+00	2026-11-21	demo.test	/	/produits/tapis-laine	4	4	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2578956798542006203	8920574328244728762	t	2026-11-13 05:22:15+00	2026-11-13 05:26:35+00	2026-11-13	demo.test	/	/produits/lampe-atelier	4	6	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6167023748090634886	5000329884033495694	f	2026-11-18 02:14:46+00	2026-11-18 02:14:46+00	2026-11-18	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4500174072648060371	8920574328244728762	t	2026-11-08 22:26:15+00	2026-11-08 22:26:15+00	2026-11-08	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6519315127876782182	9127418732810750686	f	2026-11-03 12:45:30+00	2026-11-03 12:47:38+00	2026-11-03	demo.test	/	/panier	4	5	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8924016200639811374	7512381313375367570	f	2026-11-22 23:24:56+00	2026-11-22 23:24:56+00	2026-11-23	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2429201223159011249	8920574328244728762	t	2026-11-04 12:55:25+00	2026-11-04 13:04:25+00	2026-11-04	demo.test	/	/panier	9	11	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7653192727504520495	4499320003775806948	f	2026-11-02 22:41:25+00	2026-11-02 22:42:22+00	2026-11-02	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1708218251006955265	7267209825261954548	f	2026-11-09 20:06:20+00	2026-11-09 20:07:49+00	2026-11-09	demo.test	/	/contact	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4137278220217798956	7618037515366491443	f	2026-11-18 22:42:37+00	2026-11-18 22:43:18+00	2026-11-18	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5374353461114032491	7067445388902823711	f	2026-11-02 10:34:49+00	2026-11-02 10:34:49+00	2026-11-02	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	73966339214344145	344574788120693066	f	2026-11-06 06:46:35+00	2026-11-06 06:46:35+00	2026-11-06	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8571599505198054377	5426145472101636679	f	2026-11-05 01:00:54+00	2026-11-05 01:07:48+00	2026-11-05	demo.test	/	/merci	7	8	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2022480828652478900	8377652082415067503	f	2026-11-14 03:54:39+00	2026-11-14 03:54:58+00	2026-11-14	demo.test	/blog/entretenir-le-bois	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4486998635230015624	4044588919407893665	f	2026-11-08 22:47:02+00	2026-11-08 22:47:02+00	2026-11-08	demo.test	/	/	1	1	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6192530879179337482	904484822332529336	f	2026-11-10 05:08:03+00	2026-11-10 05:09:23+00	2026-11-10	demo.test	/blog/choisir-une-lampe	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	943105894600298452	7783067643521180217	f	2026-11-09 15:46:31+00	2026-11-09 15:46:31+00	2026-11-09	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3664169072904597795	6054714594425443625	f	2026-11-12 12:34:01+00	2026-11-12 12:36:36+00	2026-11-12	demo.test	/	/produits	4	5	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6035985435853115130	430348320460603806	t	2026-11-11 00:01:19+00	2026-11-11 00:03:54+00	2026-11-11	demo.test	/	/produits/chaise-bistrot	3	4	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3735679755017312153	4671808903678749481	f	2026-11-21 19:56:17+00	2026-11-21 19:56:22+00	2026-11-21	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5954179033245703017	2196229523881850616	f	2026-11-11 15:06:46+00	2026-11-11 15:07:59+00	2026-11-11	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2152513578546503491	675211015403910568	f	2026-11-04 10:42:09+00	2026-11-04 10:45:20+00	2026-11-04	demo.test	/	/produits/chaise-bistrot	3	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1235682132818778620	7806117183919941080	f	2026-11-11 16:46:58+00	2026-11-11 16:46:58+00	2026-11-11	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2358981139668855550	1326422008395539103	f	2026-11-10 13:29:09+00	2026-11-10 13:34:03+00	2026-11-10	demo.test	/	/produits/table-ferme	5	6	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2868692002192806026	5049654562156433877	f	2026-11-08 17:01:19+00	2026-11-08 17:01:19+00	2026-11-08	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3009491917659946118	1949719674101928967	f	2026-11-20 17:51:49+00	2026-11-20 17:53:30+00	2026-11-20	demo.test	/	/produits/tapis-laine	3	3	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	3069715565549397340	5594006346020053534	f	2026-11-22 20:33:11+00	2026-11-22 20:35:57+00	2026-11-22	demo.test	/	/produits/tapis-laine	3	3	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6057663723173840749	6454874908314175402	f	2026-11-14 21:57:09+00	2026-11-14 21:57:09+00	2026-11-14	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6693059290328252964	9123966817918758051	f	2026-11-17 22:39:24+00	2026-11-17 22:39:24+00	2026-11-17	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1136538899319671039	1805359005233521559	f	2026-11-20 11:16:51+00	2026-11-20 11:17:51+00	2026-11-20	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	5404872676561384175	2569465412428518600	f	2026-11-11 02:34:39+00	2026-11-11 02:40:59+00	2026-11-11	demo.test	/	/panier	7	10	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	8000130175876635917	4562924329045792901	f	2026-11-12 07:38:38+00	2026-11-12 07:38:38+00	2026-11-12	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2665069497848339382	2831374028829032932	f	2026-11-22 12:45:36+00	2026-11-22 12:46:22+00	2026-11-22	demo.test	/blog/choisir-une-lampe	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	580390367646225224	237542763728686724	f	2026-11-10 14:59:13+00	2026-11-10 14:59:13+00	2026-11-10	demo.test	/	/	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3448508138820334316	9071153702980526497	t	2026-11-11 13:56:07+00	2026-11-11 14:03:36+00	2026-11-11	demo.test	/	/merci	7	9	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3169478819879034887	4270958596871583112	f	2026-11-13 18:26:40+00	2026-11-13 18:26:40+00	2026-11-13	demo.test	/blog/entretenir-le-bois	/blog/entretenir-le-bois	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6393469401411014047	272649590082326288	t	2026-11-02 19:28:07+00	2026-11-02 19:33:28+00	2026-11-02	demo.test	/	/panier	5	6	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	9195818864628192044	272649590082326288	t	2026-11-18 14:59:27+00	2026-11-18 15:00:01+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3138296678273111319	944968938548314511	f	2026-11-18 23:23:57+00	2026-11-18 23:26:28+00	2026-11-19	demo.test	/	/produits/lampe-atelier	3	4	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1780857751491266003	7329957453326182889	f	2026-11-05 01:45:23+00	2026-11-05 01:50:20+00	2026-11-05	demo.test	/	/produits	6	7	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3977003165344385755	1793058355655157870	f	2026-11-02 01:51:17+00	2026-11-02 01:56:18+00	2026-11-02	demo.test	/	/panier	6	7	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2146711451912572380	3647620095731711481	f	2026-11-19 19:02:26+00	2026-11-19 19:07:09+00	2026-11-19	demo.test	/	/commande	9	10	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	5758625818579396480	272649590082326288	t	2026-11-16 00:11:53+00	2026-11-16 00:16:18+00	2026-11-16	demo.test	/	/panier	5	6	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1727703958636170642	8409604265068808533	f	2026-11-07 09:53:56+00	2026-11-07 09:53:56+00	2026-11-07	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	306598545949221166	1098981029283127500	f	2026-11-10 18:32:13+00	2026-11-10 18:33:44+00	2026-11-10	demo.test	/blog/choisir-une-lampe	/produits	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4862259395718045973	430348320460603806	t	2026-11-15 00:42:45+00	2026-11-15 00:48:49+00	2026-11-15	demo.test	/	/produits/lampe-atelier	6	9	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8821450084883852268	4388622084549392793	f	2026-11-16 19:17:25+00	2026-11-16 19:19:33+00	2026-11-16	demo.test	/	/produits/chaise-bistrot	3	3	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6466722855087052736	5152563145303958557	f	2026-11-20 20:37:54+00	2026-11-20 20:43:44+00	2026-11-20	demo.test	/	/merci	6	7	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6750588537470464294	7322317779265340678	f	2026-11-04 17:28:37+00	2026-11-04 17:29:45+00	2026-11-04	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3249949487892225732	1113650107330992043	f	2026-11-22 14:35:06+00	2026-11-22 14:35:06+00	2026-11-22	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8885197463274851234	6617607376622252302	t	2026-11-15 22:01:26+00	2026-11-15 22:01:26+00	2026-11-15	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1714313162098998808	32885400156897773	f	2026-11-18 10:52:00+00	2026-11-18 10:52:37+00	2026-11-18	demo.test	/	/contact	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1838860039426144785	2703482789246087932	f	2026-11-10 18:41:20+00	2026-11-10 18:42:26+00	2026-11-10	demo.test	/	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8350974527020570917	9005293118352752661	f	2026-11-11 23:03:35+00	2026-11-11 23:04:30+00	2026-11-12	demo.test	/	/contact	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	6069505364562186258	8955754771116006738	f	2026-11-18 14:12:57+00	2026-11-18 14:15:50+00	2026-11-18	demo.test	/	/produits/table-ferme	3	4	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	996174551063741904	8612718188267282712	f	2026-11-16 23:21:44+00	2026-11-16 23:24:13+00	2026-11-17	demo.test	/	/produits/table-ferme	3	4	3	exemple-partenaire.fr	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8612368479229952611	272649590082326288	t	2026-11-13 03:43:50+00	2026-11-13 03:43:50+00	2026-11-13	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1511273450002347047	4583241365217357851	f	2026-11-03 19:23:50+00	2026-11-03 19:24:00+00	2026-11-03	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2558638503691909805	6449524689421444948	f	2026-11-18 16:17:09+00	2026-11-18 16:18:42+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	8455626678335219627	7649944947005403275	f	2026-11-11 02:31:33+00	2026-11-11 02:34:39+00	2026-11-11	demo.test	/	/produits	4	4	1	google.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	4572752029432572476	3671514391007788878	f	2026-11-08 11:12:57+00	2026-11-08 11:14:15+00	2026-11-08	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2630679854522849437	1416325918736055002	f	2026-11-19 08:17:53+00	2026-11-19 08:17:53+00	2026-11-19	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5494741552916883111	3303598877767431640	f	2026-11-04 19:07:03+00	2026-11-04 19:15:07+00	2026-11-04	demo.test	/	/merci	9	11	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8652272781677604252	8176796214437331595	f	2026-11-19 11:04:58+00	2026-11-19 11:04:58+00	2026-11-19	demo.test	/	/	1	1	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	7307318835819547240	3868611321456406515	f	2026-11-09 19:49:41+00	2026-11-09 19:51:13+00	2026-11-09	demo.test	/blog/choisir-une-lampe	/produits	2	2	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3720076283188365920	8040559633645044155	f	2026-11-14 13:09:47+00	2026-11-14 13:13:21+00	2026-11-14	demo.test	/	/produits/table-ferme	6	6	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	369845094197301230	1698749048742221089	f	2026-11-22 00:39:58+00	2026-11-22 00:42:12+00	2026-11-22	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4664522126772686330	1477410179367143103	f	2026-11-12 00:57:12+00	2026-11-12 01:01:41+00	2026-11-12	demo.test	/	/commande	5	6	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7595339738255701948	6617607376622252302	t	2026-11-21 22:27:22+00	2026-11-21 22:32:42+00	2026-11-21	demo.test	/	/merci	7	8	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6198904816263475720	3303598877767431640	f	2026-11-19 16:28:30+00	2026-11-19 16:30:03+00	2026-11-19	demo.test	/blog/entretenir-le-bois	/produits	2	2	3	exemple-partenaire.fr	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	2176362789241046441	8556293780258197514	f	2026-11-02 19:48:35+00	2026-11-02 19:48:35+00	2026-11-02	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	286388217529087622	272649590082326288	t	2026-11-09 03:47:38+00	2026-11-09 03:53:24+00	2026-11-09	demo.test	/	/produits	8	9	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	6090021568582058014	7760241663348146595	f	2026-11-03 23:44:23+00	2026-11-03 23:44:32+00	2026-11-04	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7529077704313916107	1396279255933794608	f	2026-11-08 10:17:01+00	2026-11-08 10:19:21+00	2026-11-08	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6900506434201967312	6115123921643243160	f	2026-11-06 21:44:52+00	2026-11-06 21:46:07+00	2026-11-06	demo.test	/	/produits	2	2	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1009208471723572932	8920574328244728762	t	2026-11-10 17:16:23+00	2026-11-10 17:16:23+00	2026-11-10	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	1470066555385831424	8533322951681397718	f	2026-11-18 16:50:45+00	2026-11-18 17:00:35+00	2026-11-18	demo.test	/	/produits/lampe-atelier	7	9	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5033723995864702379	5727373575343384050	f	2026-11-21 03:02:19+00	2026-11-21 03:05:32+00	2026-11-21	demo.test	/	/produits	4	4	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3223347628170055567	272649590082326288	t	2026-11-06 21:44:35+00	2026-11-06 21:44:35+00	2026-11-06	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	7285689985845139226	7934400188398226962	f	2026-11-15 02:16:51+00	2026-11-15 02:17:06+00	2026-11-15	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	4419119450162358023	3046201519823314662	f	2026-11-18 21:54:33+00	2026-11-18 21:54:33+00	2026-11-18	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5136162390980604172	3046201519823314662	f	2026-11-03 10:59:34+00	2026-11-03 10:59:34+00	2026-11-03	demo.test	/	/	1	1	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	2950543135107818747	6961644765838819402	f	2026-11-14 07:39:20+00	2026-11-14 07:39:20+00	2026-11-14	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1363954270831233929	754650463400530214	f	2026-11-11 08:49:50+00	2026-11-11 08:53:39+00	2026-11-11	demo.test	/	/produits/tapis-laine	4	5	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5450801762539700521	4310203253451917002	f	2026-11-08 02:01:45+00	2026-11-08 02:04:37+00	2026-11-08	demo.test	/	/panier	4	5	3	exemple-partenaire.fr	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1259082364238251555	6617607376622252302	t	2026-11-08 02:36:39+00	2026-11-08 02:37:15+00	2026-11-08	demo.test	/	/produits/lampe-atelier	3	3	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	4114438201884549657	2138736046580237337	f	2026-11-15 23:06:54+00	2026-11-15 23:15:51+00	2026-11-16	demo.test	/	/merci	9	10	3	exemple-partenaire.fr	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2670318831711764828	2871968625874499454	f	2026-11-21 13:52:31+00	2026-11-21 13:52:31+00	2026-11-21	demo.test	/	/	1	1	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	8255047054019362045	8862911957224855634	f	2026-11-04 19:47:35+00	2026-11-04 19:52:50+00	2026-11-04	demo.test	/	/panier	5	6	1	google.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2407243602670033156	8021324529267653225	f	2026-11-07 02:50:17+00	2026-11-07 02:52:28+00	2026-11-07	demo.test	/	/produits/chaise-bistrot	3	3	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	1525064263993988480	2599939830743120365	f	2026-11-17 09:23:21+00	2026-11-17 09:29:03+00	2026-11-17	demo.test	/	/produits	5	6	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	3257226689309496834	2271815510194797771	f	2026-11-19 04:14:27+00	2026-11-19 04:15:25+00	2026-11-19	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	3519625167884230632	820289167234158520	f	2026-11-07 17:34:00+00	2026-11-07 17:34:00+00	2026-11-07	demo.test	/blog/choisir-une-lampe	/blog/choisir-une-lampe	1	1	2	facebook.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	1001022751184008342	9181443865400795222	f	2026-11-18 16:38:19+00	2026-11-18 16:39:10+00	2026-11-18	demo.test	/	/contact	2	2	2	facebook.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3301570983280166514	8533322951681397718	f	2026-11-02 10:21:31+00	2026-11-02 10:22:10+00	2026-11-02	demo.test	/	/contact	2	2	1	bing.com	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	6580716100250928048	272649590082326288	t	2026-11-20 02:18:25+00	2026-11-20 02:22:00+00	2026-11-20	demo.test	/	/panier	5	6	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7537037122255600523	2763291698643986485	f	2026-11-06 13:36:56+00	2026-11-06 13:37:27+00	2026-11-06	demo.test	/	/produits	2	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	3081073079750538842	5967625074847668153	f	2026-11-07 17:21:49+00	2026-11-07 17:23:17+00	2026-11-07	demo.test	/blog/entretenir-le-bois	/produits	2	2	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	5972306782411924162	736979953632089386	f	2026-11-22 13:55:13+00	2026-11-22 13:56:08+00	2026-11-22	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	8073102931096197470	4328445391109996640	f	2026-11-14 03:54:43+00	2026-11-14 03:54:43+00	2026-11-14	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	7734899796424534183	65871706946051770	f	2026-11-17 05:14:08+00	2026-11-17 05:14:35+00	2026-11-17	demo.test	/	/produits	2	2	1	google.com	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2037405558432905291	874264577268171393	f	2026-11-19 05:09:51+00	2026-11-19 05:16:30+00	2026-11-19	demo.test	/	/merci	8	9	1	bing.com	\N	\N	\N	1	Firefox	macOS	fr-FR	1440	\N
1	1677216482836180872	7865048943001818836	f	2026-11-11 18:41:58+00	2026-11-11 18:46:37+00	2026-11-11	demo.test	/	/produits	4	5	0	\N	\N	\N	\N	2	Chrome	Android	fr-FR	1440	\N
1	2816868404654684251	590991244789820042	f	2026-11-21 20:28:25+00	2026-11-21 20:33:27+00	2026-11-21	demo.test	/	/commande	5	6	1	google.com	\N	\N	\N	2	Safari	iOS	fr-FR	1440	\N
1	5494943688755319849	7004792183789986984	f	2026-11-07 13:24:58+00	2026-11-07 13:24:58+00	2026-11-07	demo.test	/	/	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	-5706695602357256920	7856578602007361302	f	2026-11-25 08:00:00+00	2026-11-25 08:02:00+00	2026-11-25	demo.test	/import	/import	1	3	1	qwant.com	\N	\N	\N	2	Firefox	Linux	fr-fr	\N	fr
1	-5709234124100879610	2366278021495470732	f	2026-11-26 22:59:00+00	2026-11-26 23:10:00+00	2026-11-26	demo.test	/import	/import/b	1	2	1	qwant.com	\N	\N	\N	2	Firefox	Linux	fr-fr	\N	fr
\.


--
-- Data for Name: sessions_y2026m12; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.sessions_y2026m12 (project_id, id, visitor_id, identified, started_at, last_at, day, entry_host, entry_path, exit_path, pageviews, events, channel, referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang, screen_w, country) FROM stdin;
1	5687824067238705362	7212955175881423620	f	2026-12-05 01:22:12.959113+00	2026-12-05 01:22:12.972887+00	2026-12-05	demo.test	/pont	/pont	1	5	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
1	5830472444214008374	2000645232234948026	t	2026-12-05 01:22:12.95159+00	2026-12-05 01:22:12.954787+00	2026-12-05	demo.test	/blog	/blog	1	2	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
1	2140240213979717953	8480477606671380489	t	2026-12-05 01:22:12.537274+00	2026-12-05 01:22:12.948347+00	2026-12-05	demo.test	/	/compte	3	4	0	\N	\N	\N	\N	1	Chrome	Windows	fr-FR	1440	\N
2	134985261569064307	7879982292821979417	t	2026-12-04 10:00:00+00	2026-12-04 10:00:00+00	2026-12-04	demo.test	/retour	/retour	1	1	0	\N	\N	\N	\N	1	Chrome	Windows	\N	\N	\N
\.


--
-- Data for Name: user_sessions; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.user_sessions (token_hash, user_id, created_at, expires_at, last_seen_at) FROM stdin;
\.


--
-- Data for Name: users; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.users (id, email, name, password_hash, created_at, disabled_at) FROM stdin;
1	dev@synalyse.test		argon2id$bfc2fee9f3b2b2b915a6ba45bb2cd7ab$13196a08a784a6acd32b6538f5288ecdb0f91c8946452a571fab4dac13c71606	2026-12-05 01:22:09.360036+00	\N
2	autre@synalyse.test		argon2id$aec2490449a560c14c019cce333a19a8$028b370034c7d2bc4cd945d9c858471238dea6470dcecb398557d6d5b7d1caf1	2026-12-05 01:22:10.629615+00	\N
\.


--
-- Data for Name: visitor_salts; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.visitor_salts (day, salt) FROM stdin;
\.


--
-- Data for Name: visitors; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.visitors (project_id, id, distinct_id, first_seen, last_seen, first_day, sessions, traits) FROM stdin;
1	8920574328244728762	u:client-2	2026-11-02 17:31:50+00	2026-11-21 06:02:21+00	2026-11-02	11	{"rang": 1, "offre": "pro"}
1	4900783932596726097	u:dan	2026-05-11 12:00:00+00	2026-05-25 12:00:00+00	2026-05-11	3	{"equipe": 3}
1	272649590082326288	u:client-4	2026-11-02 19:28:07+00	2026-11-22 17:47:22+00	2026-11-02	12	{"rang": 0, "offre": "essai"}
1	6575153306945103130	u:ben	2026-05-05 12:00:00+00	2026-05-19 12:00:00+00	2026-05-05	2	{"equipe": 3}
1	6446161339810236477	u:ana	2026-05-04 12:00:00+00	2026-05-26 12:00:00+00	2026-05-04	5	{"equipe": 3}
1	5141165393339570953	u:cleo	2026-05-09 12:00:00+00	2026-05-09 12:00:00+00	2026-05-09	1	{"equipe": 4}
1	6617607376622252302	u:client-3	2026-11-02 17:54:29+00	2026-11-22 22:18:12+00	2026-11-02	12	{"rang": 1, "offre": "pro"}
1	430348320460603806	u:client-1	2026-11-03 00:27:41+00	2026-11-21 01:18:20+00	2026-11-03	11	{"rang": 2, "offre": "essai"}
1	9071153702980526497	u:client-0	2026-11-03 17:56:09+00	2026-11-22 21:30:41+00	2026-11-03	11	{"rang": 3, "offre": "pro"}
1	2000645232234948026	c0nsent-reprise-0001	2026-12-05 01:22:12.95159+00	2026-12-05 01:22:12.954787+00	2026-12-05	1	{}
1	8480477606671380489	u:77	2026-12-05 01:22:12.948347+00	2026-12-05 01:22:12.948347+00	2026-12-05	1	{"offre": "pro", "sieges": 3}
2	7879982292821979417	u:fidele	2026-11-20 09:00:00+00	2026-12-04 10:00:00+00	2026-11-20	3	{"offre": "pro"}
3	5245062229552964560	u:voisin	2026-11-10 15:05:00+00	2026-11-10 15:05:00+00	2026-11-10	1	{}
\.


--
-- Name: api_tokens_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.api_tokens_id_seq', 2, true);


--
-- Name: events_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.events_id_seq', 1716, true);


--
-- Name: funnels_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.funnels_id_seq', 1, true);


--
-- Name: goals_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.goals_id_seq', 4, true);


--
-- Name: organizations_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.organizations_id_seq', 2, true);


--
-- Name: projects_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.projects_id_seq', 3, true);


--
-- Name: users_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.users_id_seq', 2, true);


--
-- Name: api_tokens api_tokens_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_tokens
    ADD CONSTRAINT api_tokens_pkey PRIMARY KEY (id);


--
-- Name: api_tokens api_tokens_token_hash_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_tokens
    ADD CONSTRAINT api_tokens_token_hash_key UNIQUE (token_hash);


--
-- Name: audience_archive_days audience_archive_days_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.audience_archive_days
    ADD CONSTRAINT audience_archive_days_pkey PRIMARY KEY (project_id, day);


--
-- Name: events events_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_pkey PRIMARY KEY (project_id, ts, id);


--
-- Name: events_y2026m05 events_y2026m05_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events_y2026m05
    ADD CONSTRAINT events_y2026m05_pkey PRIMARY KEY (project_id, ts, id);


--
-- Name: events_y2026m10 events_y2026m10_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events_y2026m10
    ADD CONSTRAINT events_y2026m10_pkey PRIMARY KEY (project_id, ts, id);


--
-- Name: events_y2026m11 events_y2026m11_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events_y2026m11
    ADD CONSTRAINT events_y2026m11_pkey PRIMARY KEY (project_id, ts, id);


--
-- Name: events_y2026m12 events_y2026m12_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events_y2026m12
    ADD CONSTRAINT events_y2026m12_pkey PRIMARY KEY (project_id, ts, id);


--
-- Name: funnels funnels_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.funnels
    ADD CONSTRAINT funnels_pkey PRIMARY KEY (id);


--
-- Name: goals goals_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.goals
    ADD CONSTRAINT goals_pkey PRIMARY KEY (id);


--
-- Name: matomo_imported_visits matomo_imported_visits_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.matomo_imported_visits
    ADD CONSTRAINT matomo_imported_visits_pkey PRIMARY KEY (project_id, matomo_site_id, visit_id);


--
-- Name: memberships memberships_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_pkey PRIMARY KEY (org_id, user_id);


--
-- Name: organizations organizations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.organizations
    ADD CONSTRAINT organizations_pkey PRIMARY KEY (id);


--
-- Name: projects projects_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.projects
    ADD CONSTRAINT projects_pkey PRIMARY KEY (id);


--
-- Name: projects projects_public_key_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.projects
    ADD CONSTRAINT projects_public_key_key UNIQUE (public_key);


--
-- Name: recordings recordings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recordings
    ADD CONSTRAINT recordings_pkey PRIMARY KEY (project_id, id);


--
-- Name: schema_migrations schema_migrations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.schema_migrations
    ADD CONSTRAINT schema_migrations_pkey PRIMARY KEY (version);


--
-- Name: sessions sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_pkey PRIMARY KEY (project_id, started_at, id);


--
-- Name: sessions_y2026m05 sessions_y2026m05_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions_y2026m05
    ADD CONSTRAINT sessions_y2026m05_pkey PRIMARY KEY (project_id, started_at, id);


--
-- Name: sessions_y2026m10 sessions_y2026m10_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions_y2026m10
    ADD CONSTRAINT sessions_y2026m10_pkey PRIMARY KEY (project_id, started_at, id);


--
-- Name: sessions_y2026m11 sessions_y2026m11_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions_y2026m11
    ADD CONSTRAINT sessions_y2026m11_pkey PRIMARY KEY (project_id, started_at, id);


--
-- Name: sessions_y2026m12 sessions_y2026m12_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions_y2026m12
    ADD CONSTRAINT sessions_y2026m12_pkey PRIMARY KEY (project_id, started_at, id);


--
-- Name: user_sessions user_sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_sessions
    ADD CONSTRAINT user_sessions_pkey PRIMARY KEY (token_hash);


--
-- Name: users users_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_pkey PRIMARY KEY (id);


--
-- Name: visitor_salts visitor_salts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.visitor_salts
    ADD CONSTRAINT visitor_salts_pkey PRIMARY KEY (day);


--
-- Name: visitors visitors_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.visitors
    ADD CONSTRAINT visitors_pkey PRIMARY KEY (project_id, id);


--
-- Name: api_tokens_project_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX api_tokens_project_idx ON public.api_tokens USING btree (project_id);


--
-- Name: audience_archive_breakdowns_lookup_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX audience_archive_breakdowns_lookup_idx ON public.audience_archive_breakdowns USING btree (project_id, dimension, day);


--
-- Name: events_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_day_idx ON ONLY public.events USING btree (project_id, day);


--
-- Name: events_session_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_session_idx ON ONLY public.events USING btree (project_id, session_id, ts);


--
-- Name: events_y2026m05_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m05_project_id_day_idx ON public.events_y2026m05 USING btree (project_id, day);


--
-- Name: events_y2026m05_project_id_session_id_ts_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m05_project_id_session_id_ts_idx ON public.events_y2026m05 USING btree (project_id, session_id, ts);


--
-- Name: events_y2026m10_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m10_project_id_day_idx ON public.events_y2026m10 USING btree (project_id, day);


--
-- Name: events_y2026m10_project_id_session_id_ts_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m10_project_id_session_id_ts_idx ON public.events_y2026m10 USING btree (project_id, session_id, ts);


--
-- Name: events_y2026m11_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m11_project_id_day_idx ON public.events_y2026m11 USING btree (project_id, day);


--
-- Name: events_y2026m11_project_id_session_id_ts_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m11_project_id_session_id_ts_idx ON public.events_y2026m11 USING btree (project_id, session_id, ts);


--
-- Name: events_y2026m12_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m12_project_id_day_idx ON public.events_y2026m12 USING btree (project_id, day);


--
-- Name: events_y2026m12_project_id_session_id_ts_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_y2026m12_project_id_session_id_ts_idx ON public.events_y2026m12 USING btree (project_id, session_id, ts);


--
-- Name: funnels_project_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX funnels_project_idx ON public.funnels USING btree (project_id) WHERE (deleted_at IS NULL);


--
-- Name: goals_project_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX goals_project_idx ON public.goals USING btree (project_id, id) WHERE (deleted_at IS NULL);


--
-- Name: memberships_user_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX memberships_user_idx ON public.memberships USING btree (user_id);


--
-- Name: projects_matomo_site_id_key; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX projects_matomo_site_id_key ON public.projects USING btree (matomo_site_id) WHERE ((matomo_site_id IS NOT NULL) AND (archived_at IS NULL));


--
-- Name: projects_org_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX projects_org_idx ON public.projects USING btree (org_id);


--
-- Name: recordings_recent_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX recordings_recent_idx ON public.recordings USING btree (project_id, started_at DESC);


--
-- Name: sessions_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_day_idx ON ONLY public.sessions USING btree (project_id, day);


--
-- Name: sessions_visitor_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_visitor_idx ON ONLY public.sessions USING btree (project_id, visitor_id, last_at DESC);


--
-- Name: sessions_y2026m05_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m05_project_id_day_idx ON public.sessions_y2026m05 USING btree (project_id, day);


--
-- Name: sessions_y2026m05_project_id_visitor_id_last_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m05_project_id_visitor_id_last_at_idx ON public.sessions_y2026m05 USING btree (project_id, visitor_id, last_at DESC);


--
-- Name: sessions_y2026m10_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m10_project_id_day_idx ON public.sessions_y2026m10 USING btree (project_id, day);


--
-- Name: sessions_y2026m10_project_id_visitor_id_last_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m10_project_id_visitor_id_last_at_idx ON public.sessions_y2026m10 USING btree (project_id, visitor_id, last_at DESC);


--
-- Name: sessions_y2026m11_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m11_project_id_day_idx ON public.sessions_y2026m11 USING btree (project_id, day);


--
-- Name: sessions_y2026m11_project_id_visitor_id_last_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m11_project_id_visitor_id_last_at_idx ON public.sessions_y2026m11 USING btree (project_id, visitor_id, last_at DESC);


--
-- Name: sessions_y2026m12_project_id_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m12_project_id_day_idx ON public.sessions_y2026m12 USING btree (project_id, day);


--
-- Name: sessions_y2026m12_project_id_visitor_id_last_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX sessions_y2026m12_project_id_visitor_id_last_at_idx ON public.sessions_y2026m12 USING btree (project_id, visitor_id, last_at DESC);


--
-- Name: user_sessions_user_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX user_sessions_user_idx ON public.user_sessions USING btree (user_id);


--
-- Name: users_email_key; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX users_email_key ON public.users USING btree (lower(email));


--
-- Name: visitors_first_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX visitors_first_day_idx ON public.visitors USING btree (project_id, first_day);


--
-- Name: visitors_recent_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX visitors_recent_idx ON public.visitors USING btree (project_id, last_seen DESC);


--
-- Name: events_y2026m05_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_pkey ATTACH PARTITION public.events_y2026m05_pkey;


--
-- Name: events_y2026m05_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_day_idx ATTACH PARTITION public.events_y2026m05_project_id_day_idx;


--
-- Name: events_y2026m05_project_id_session_id_ts_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_session_idx ATTACH PARTITION public.events_y2026m05_project_id_session_id_ts_idx;


--
-- Name: events_y2026m10_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_pkey ATTACH PARTITION public.events_y2026m10_pkey;


--
-- Name: events_y2026m10_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_day_idx ATTACH PARTITION public.events_y2026m10_project_id_day_idx;


--
-- Name: events_y2026m10_project_id_session_id_ts_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_session_idx ATTACH PARTITION public.events_y2026m10_project_id_session_id_ts_idx;


--
-- Name: events_y2026m11_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_pkey ATTACH PARTITION public.events_y2026m11_pkey;


--
-- Name: events_y2026m11_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_day_idx ATTACH PARTITION public.events_y2026m11_project_id_day_idx;


--
-- Name: events_y2026m11_project_id_session_id_ts_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_session_idx ATTACH PARTITION public.events_y2026m11_project_id_session_id_ts_idx;


--
-- Name: events_y2026m12_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_pkey ATTACH PARTITION public.events_y2026m12_pkey;


--
-- Name: events_y2026m12_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_day_idx ATTACH PARTITION public.events_y2026m12_project_id_day_idx;


--
-- Name: events_y2026m12_project_id_session_id_ts_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.events_session_idx ATTACH PARTITION public.events_y2026m12_project_id_session_id_ts_idx;


--
-- Name: sessions_y2026m05_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_pkey ATTACH PARTITION public.sessions_y2026m05_pkey;


--
-- Name: sessions_y2026m05_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_day_idx ATTACH PARTITION public.sessions_y2026m05_project_id_day_idx;


--
-- Name: sessions_y2026m05_project_id_visitor_id_last_at_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_visitor_idx ATTACH PARTITION public.sessions_y2026m05_project_id_visitor_id_last_at_idx;


--
-- Name: sessions_y2026m10_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_pkey ATTACH PARTITION public.sessions_y2026m10_pkey;


--
-- Name: sessions_y2026m10_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_day_idx ATTACH PARTITION public.sessions_y2026m10_project_id_day_idx;


--
-- Name: sessions_y2026m10_project_id_visitor_id_last_at_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_visitor_idx ATTACH PARTITION public.sessions_y2026m10_project_id_visitor_id_last_at_idx;


--
-- Name: sessions_y2026m11_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_pkey ATTACH PARTITION public.sessions_y2026m11_pkey;


--
-- Name: sessions_y2026m11_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_day_idx ATTACH PARTITION public.sessions_y2026m11_project_id_day_idx;


--
-- Name: sessions_y2026m11_project_id_visitor_id_last_at_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_visitor_idx ATTACH PARTITION public.sessions_y2026m11_project_id_visitor_id_last_at_idx;


--
-- Name: sessions_y2026m12_pkey; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_pkey ATTACH PARTITION public.sessions_y2026m12_pkey;


--
-- Name: sessions_y2026m12_project_id_day_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_day_idx ATTACH PARTITION public.sessions_y2026m12_project_id_day_idx;


--
-- Name: sessions_y2026m12_project_id_visitor_id_last_at_idx; Type: INDEX ATTACH; Schema: public; Owner: -
--

ALTER INDEX public.sessions_visitor_idx ATTACH PARTITION public.sessions_y2026m12_project_id_visitor_id_last_at_idx;


--
-- Name: api_tokens api_tokens_created_by_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_tokens
    ADD CONSTRAINT api_tokens_created_by_fkey FOREIGN KEY (created_by) REFERENCES public.users(id) ON DELETE SET NULL;


--
-- Name: api_tokens api_tokens_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.api_tokens
    ADD CONSTRAINT api_tokens_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: audience_archive_breakdowns audience_archive_breakdowns_project_id_day_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.audience_archive_breakdowns
    ADD CONSTRAINT audience_archive_breakdowns_project_id_day_fkey FOREIGN KEY (project_id, day) REFERENCES public.audience_archive_days(project_id, day) ON DELETE CASCADE;


--
-- Name: audience_archive_days audience_archive_days_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.audience_archive_days
    ADD CONSTRAINT audience_archive_days_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: funnels funnels_created_by_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.funnels
    ADD CONSTRAINT funnels_created_by_fkey FOREIGN KEY (created_by) REFERENCES public.users(id) ON DELETE SET NULL;


--
-- Name: funnels funnels_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.funnels
    ADD CONSTRAINT funnels_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: goals goals_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.goals
    ADD CONSTRAINT goals_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: matomo_imported_visits matomo_imported_visits_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.matomo_imported_visits
    ADD CONSTRAINT matomo_imported_visits_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: memberships memberships_org_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_org_id_fkey FOREIGN KEY (org_id) REFERENCES public.organizations(id) ON DELETE CASCADE;


--
-- Name: memberships memberships_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memberships
    ADD CONSTRAINT memberships_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;


--
-- Name: projects projects_org_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.projects
    ADD CONSTRAINT projects_org_id_fkey FOREIGN KEY (org_id) REFERENCES public.organizations(id) ON DELETE CASCADE;


--
-- Name: recordings recordings_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recordings
    ADD CONSTRAINT recordings_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- Name: user_sessions user_sessions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_sessions
    ADD CONSTRAINT user_sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;


--
-- Name: visitors visitors_project_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.visitors
    ADD CONSTRAINT visitors_project_id_fkey FOREIGN KEY (project_id) REFERENCES public.projects(id) ON DELETE CASCADE;


--
-- PostgreSQL database dump complete
--


