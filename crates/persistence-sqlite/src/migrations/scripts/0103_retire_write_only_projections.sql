-- Drop derived write-only rows, not the index checkpoints or capability producers.
DROP TABLE content_index_entries;
DROP TABLE structure_run_capability_roles;
