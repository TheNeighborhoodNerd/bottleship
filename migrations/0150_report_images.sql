-- Pictures sent with a report (#518 task 6). Each is drawn afresh before it
-- is saved (so hidden details such as where a photo was taken are gone) and
-- kept as a PNG. Deleted with the report.
CREATE TABLE report_images (
    id         INTEGER PRIMARY KEY,
    report_id  INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    png        BLOB NOT NULL,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX report_images_by_report ON report_images (report_id);
