-- Graphs an admin saved on the Graphs page (0.0.6, 2026-12-22): what to ask
-- a Prometheus or Grafana connection, and how to draw the answer.
CREATE TABLE query_graphs (
    -- Never given out twice: an item that showed a removed graph must not
    -- show a later one, which other people may not be meant to see.
    id            INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    -- A PromQL query, or panel:<dashboard>/<number>.
    query         TEXT NOT NULL CHECK (length(query) BETWEEN 1 AND 2000),
    span          TEXT NOT NULL,
    shown         TEXT NOT NULL,
    made_at       INTEGER NOT NULL
) STRICT;
CREATE INDEX query_graphs_connection ON query_graphs (connection_id);

-- The last answer for each stretch a dashboard's Graph item offers. Only
-- for graphs that are on a dashboard; the address says where it came from.
-- asked_at also counts a try that failed, which leaves the lines alone.
CREATE TABLE query_graph_lines (
    graph_id INTEGER NOT NULL REFERENCES query_graphs (id) ON DELETE CASCADE,
    span     TEXT NOT NULL,
    address  TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    lines    TEXT NOT NULL,
    PRIMARY KEY (graph_id, span)
) STRICT, WITHOUT ROWID;
