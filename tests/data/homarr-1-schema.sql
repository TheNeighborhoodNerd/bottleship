-- Homarr 1.x's tables as its migrations leave them: only what the import reads, and one
-- of its secret tables. Made-up data below.
CREATE TABLE `app` (`id` text PRIMARY KEY NOT NULL, `name` text NOT NULL, `description` text,
            `icon_url` text NOT NULL, `href` text, `ping_url` text);
        CREATE TABLE `board` (`id` text PRIMARY KEY NOT NULL, `name` text NOT NULL,
            `is_public` integer DEFAULT false NOT NULL, `creator_id` text, `page_title` text,
            `meta_title` text, `logo_image_url` text, `favicon_image_url` text,
            `background_image_url` text, `background_image_attachment` text DEFAULT 'fixed' NOT NULL,
            `background_image_repeat` text DEFAULT 'no-repeat' NOT NULL,
            `background_image_size` text DEFAULT 'cover' NOT NULL,
            `primary_color` text DEFAULT '#fa5252' NOT NULL,
            `secondary_color` text DEFAULT '#fd7e14' NOT NULL, `opacity` integer DEFAULT 100 NOT NULL,
            `custom_css` text, `disable_status` integer DEFAULT false NOT NULL,
            `item_radius` text DEFAULT 'lg' NOT NULL, `icon_color` text);
        CREATE TABLE "item" (`id` text PRIMARY KEY NOT NULL, `board_id` text NOT NULL,
            `kind` text NOT NULL, `options` text DEFAULT '{"json": {}}' NOT NULL,
            `advanced_options` text DEFAULT '{"json": {}}' NOT NULL);
        CREATE TABLE `item_layout` (`item_id` text NOT NULL, `section_id` text NOT NULL,
            `layout_id` text NOT NULL, `x_offset` integer NOT NULL, `y_offset` integer NOT NULL,
            `width` integer NOT NULL, `height` integer NOT NULL);
        CREATE TABLE `layout` (`id` text PRIMARY KEY NOT NULL, `name` text NOT NULL,
            `board_id` text NOT NULL, `column_count` integer NOT NULL,
            `breakpoint` integer DEFAULT 0 NOT NULL,
            `left_gutter_column_count` integer DEFAULT 0 NOT NULL,
            `right_gutter_column_count` integer DEFAULT 0 NOT NULL,
            `role` text DEFAULT 'custom' NOT NULL, `resize_source` text);
        CREATE TABLE "section" (`id` text PRIMARY KEY NOT NULL, `board_id` text NOT NULL,
            `kind` text NOT NULL, `x_offset` integer, `y_offset` integer, `name` text,
            `options` text DEFAULT '{"json": {}}');
        CREATE TABLE `section_layout` (`section_id` text NOT NULL, `layout_id` text NOT NULL,
            `parent_section_id` text, `x_offset` integer NOT NULL, `y_offset` integer NOT NULL,
            `width` integer NOT NULL, `height` integer NOT NULL);
        CREATE TABLE `integration` (`id` text PRIMARY KEY NOT NULL, `name` text NOT NULL,
            `url` text NOT NULL, `kind` text NOT NULL, `app_id` text, `external_url` text);
        CREATE TABLE `integration_item` (`item_id` text NOT NULL, `integration_id` text NOT NULL);
        CREATE TABLE "search_engine" (`id` text PRIMARY KEY NOT NULL, `icon_url` text NOT NULL,
            `name` text NOT NULL, `short` text NOT NULL, `description` text, `url_template` text,
            `type` text DEFAULT 'generic' NOT NULL, `integration_id` text);
        CREATE TABLE `integrationSecret` (`kind` text NOT NULL, `value` text NOT NULL,
            `updated_at` integer, `integration_id` text NOT NULL);
