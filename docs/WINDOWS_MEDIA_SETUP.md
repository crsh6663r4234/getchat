# Windows VDS media setup

On Windows Server, set `GHOSTCHAT_MEDIA_ADVERTISE_IP` to a reachable numeric IP and restart the server. Allow inbound UDP and TCP for the media port (38242 by default) on the appropriate Windows Firewall network profile. See [DEPLOYMENT.md](DEPLOYMENT.md) for NAT and firewall setup and [VOICE.md](VOICE.md) for desktop capture permissions. LiveKit settings are unused.
