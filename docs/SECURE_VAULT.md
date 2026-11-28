# Isolated SQLCipher vault (removed)

The opt-in `secure_vault` module and its `sqlcipher-vault` feature were removed in Muhabbet 6.0.0. The app never used them. Credentials are kept in Windows Credential Manager; the server database is plain SQLite. See [SECURITY.md](SECURITY.md).
