# Home Assistant Integration

Michi Micro Server integrates with Home Assistant through MQTT Discovery. The
integration is implemented and starts only when the `homeassistant` module is
enabled and `MICHI_MQTT_HOST` is configured.

## What is exposed

The server publishes 15 canonical Home Assistant entities:

- **8 sensors** — track title, artist, album, playback state, volume, server
  status and related now-playing fields.
- **6 buttons** — play/pause, play, pause, stop, next track and previous track.
- **1 number** — volume setpoint.

Entities use the `michi_*` unique-ID namespace and appear automatically under the
Home Assistant MQTT integration.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `MICHI_MQTT_HOST` | — | MQTT broker host; enables the integration |
| `MICHI_MQTT_PORT` | `1883` | MQTT broker port |
| `MICHI_MQTT_USER` | — | Optional broker username |
| `MICHI_MQTT_PASS` | — | Optional broker password |

The `homeassistant` module must be enabled in the server module configuration.
If `MICHI_MQTT_HOST` is absent, the worker logs that the integration is disabled
and does not start.

Example:

```bash
MICHI_MQTT_HOST=core-mosquitto
MICHI_MQTT_PORT=1883
MICHI_MQTT_USER=michi
MICHI_MQTT_PASS=change-me
```

## Transport and security

MQTT is currently **plaintext only**. The client does not expose TLS options, so
run the broker on a trusted LAN or tunnel it through a private network. Do not
expose an unauthenticated MQTT broker to the internet.

The integration is an observation/control bridge, not a second playback
authority. Playback state remains owned by Michi Micro Server; Home Assistant
commands are applied through the existing playback path.

## Limitations

- No MQTT TLS or client-certificate support in the current implementation.
- Discovery is Home-Assistant-specific; no generic MQTT schema is documented.
- Home Assistant sees the server state that the bridge publishes; it is not a
  replacement for the Michi Link or `/api/v1` contracts.
- If the broker is unavailable, the integration retries without blocking the
  HTTP server.
