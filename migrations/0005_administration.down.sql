ALTER TABLE conversations DROP CONSTRAINT IF EXISTS fk_conversations_server;
DROP TABLE IF EXISTS role_permissions;
DROP TABLE IF EXISTS permissions;
DROP TABLE IF EXISTS server_members;
DROP TABLE IF EXISTS roles;
DROP TABLE IF EXISTS servers;
