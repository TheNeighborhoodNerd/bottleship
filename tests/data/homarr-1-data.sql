INSERT INTO app VALUES ('a1', 'Jellyfin', NULL, 'https://cdn.example/j.svg',
            'https://jf.example', 'http://192.168.113.1:8096'), ('a2', 'Other', 'Words', 'x', NULL, NULL);
        INSERT INTO board (id, name, page_title, opacity, background_image_url, custom_css) VALUES
            ('b1', 'home', 'My home', 60, '/api/x', '.a{}'), ('b2', 'other', NULL, 400, NULL, NULL);
        INSERT INTO layout VALUES
            ('l1', 'Mobile', 'b1', 3, 0, 0, 0, 'mobile', NULL),
            ('l2', 'Desktop', 'b1', 24, 770, 1, 1, 'base', NULL),
            ('l3', 'Odd', 'nowhere', 3, 0, 0, 0, 'mobile', NULL);
        INSERT INTO section (id, board_id, kind, x_offset, y_offset, name) VALUES
            ('s1', 'b1', 'empty', -1, 0, NULL), ('s2', 'b1', 'empty', 0, 0, NULL),
            ('s3', 'b1', 'empty', 1, 0, NULL), ('s4', 'b1', 'container', NULL, NULL, 'Box'),
            ('s5', 'b2', 'empty', 0, 0, NULL);
        INSERT INTO item (id, board_id, kind, options) VALUES
            ('i1', 'b1', 'app', '{"json": {"appId": "a1"}}'),
            ('i2', 'b1', 'calendar', '{"json": {"viewMode": "month"}}'),
            ('i3', 'b1', 'app', 'not json'), ('i4', 'b1', 'app', '{"json": {"appId": "gone"}}');
        INSERT INTO item_layout VALUES
            ('i1', 's1', 'l2', 0, 1, 1, 1), ('i1', 's2', 'l1', 0, 0, 1, 1),
            ('i2', 's2', 'l2', 4, 0, 4, 3), ('i2', 's5', 'l2', 0, 0, 1, 1),
            ('i2', 's2', 'l1', 0, 0, 0, 1), ('i2', 's2', 'l1', -3, 0, 1, 1),
            ('gone', 's2', 'l2', 0, 0, 1, 1);
        INSERT INTO integration VALUES ('n1', 'Shows', 'http://192.168.113.1:8989', 'sonarr', NULL, NULL);
        INSERT INTO integration_item VALUES ('i2', 'n1'), ('i2', 'gone');
        INSERT INTO search_engine (id, icon_url, name, short, url_template, type) VALUES
            ('e1', '', 'Docs', 'docs', 'https://docs.example/?q=%s', 'generic'),
            ('e3', '', 'Homarr Docs', 'hdocs', 'https://homarr.dev/search?q=%s', 'generic'),
            ('e2', '', 'Seerr', 'seerr', NULL, 'fromIntegration');
        INSERT INTO integrationSecret VALUES ('apiKey', 'SECRET9', 0, 'n1');
