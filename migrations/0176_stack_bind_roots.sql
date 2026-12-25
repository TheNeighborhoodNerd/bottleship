-- Stacks security review (2026-12-13): the folders of the machine a stack
-- may mount besides its own (GHOSTSHIP_STACK_BIND_ROOTS), as its Ghostship
-- last listed them, so Bottleship previews the same checks. JSON list.
ALTER TABLE machine_stacks ADD COLUMN bind_roots TEXT NOT NULL DEFAULT '[]';
