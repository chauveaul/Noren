Interfaces and addresses come from SystemConfiguration, Wi-Fi details from CoreWLAN.

macOS treats the network name as location data: without the Location permission `{essid}`
shows `essid-fallback` and the module gets `.essid-unavailable` and `.no-permission`.
`essid-map` names networks by their gateway's MAC address instead, with no permission.
A connected VPN adds `.vpn`.
