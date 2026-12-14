Smart lights, plugs and thermostats usually each come with their own app and
their own cloud. [Home Assistant](service:homeassistant) puts all of them in one
app on your server. Automations such as "lights on at sunset" run at home, so
they keep working when the internet or a maker's cloud is down.

## What you need

- About 30 minutes.
- The addresses of devices you want to add, from your router's list of
  connected devices.
- For Zigbee devices (many bulbs, buttons and sensors): a Zigbee USB stick,
  such as a Sonoff or ConBee stick.

## 1. Turn on Home Assistant

Open [Home Assistant](service:homeassistant), switch it on and apply the change.
The first start downloads the app and can take a few minutes on a slow
connection. Then open {{service.homeassistant.url}}.

You log in to the homeserver first. Home Assistant then asks you to create the
owner account, name your home and set its location. The location is used for
sunrise, sunset and the weather, and stays on your server.

> [!tip]
> Use a strong password for the owner account. It is a second lock behind the
> homeserver login.

## 2. Add your devices

In Home Assistant, go to **Settings → Devices & services → Add integration** and
search for the brand, for example Shelly, Philips Hue, Sonos or ESPHome. Most
integrations ask for the device's address on your home network.

Home Assistant runs in its own isolated network on the server, so it does not
suggest devices under **Discovered**. Either add each device by its address, or
turn on [Find devices automatically](option:homeassistant.discovery). TVs,
speakers, HomeKit and Hue devices then show up by themselves.

> [!warning]
> With Find devices automatically on, Home Assistant shares the server's network
> and can reach the server's own services. Turn it on only when you need it.

> [!tip]
> Ask your router to always give each device the same address (**fixed IP** or
> **address reservation**), or a device added by address drops out when its
> address changes.

Bluetooth sensors, locks and plant monitors need a Bluetooth adapter in the
server (many mini PCs have one, or use a small USB dongle). Turn on
[Bluetooth](option:homeassistant.bluetooth), together with Find devices
automatically for the best range and reliability. Home Assistant then shows
nearby Bluetooth devices by itself.

Devices that only work through the maker's cloud (many cheap Wi-Fi plugs) are
added with the maker's account in the same place. They then depend on the
internet again.

## 3. Add Zigbee devices with a USB stick

Skip this step if you have no Zigbee devices.

1. Plug the Zigbee stick into the server. A short USB extension cable keeps it
   away from the server's interference and gives better range.
2. Open [USB devices](option:homeassistant.devices), click **Refresh** and tick
   the stick. It shows with its maker and model.
3. Apply the change. Home Assistant restarts with the stick.
4. In Home Assistant, add the integration **Zigbee Home Automation** and pick
   the stick from the list (the long name with the same maker and model).
5. Click **Add device** in the integration and put each Zigbee device into
   pairing mode, as its manual describes.

> [!warning]
> While a ticked stick is unplugged, Home Assistant does not start. Plug it back
> in, or untick it. After you replug the stick, restart Home Assistant from
> **Settings → System**.

> [!tip]
> Z-Wave and Thread sticks, Zigbee2MQTT, an MQTT broker, Matter and the ESPHome
> dashboard need extra programs next to Home Assistant. With the assistant on,
> ask it to set one up. Zigbee through Zigbee Home Automation works on its own.

## 4. Automate

Go to **Settings → Automations & scenes → Create automation**. Start with
something simple, such as "turn on the hallway light at sunset" or "send me a
notification when the washing machine plug drops below 5 watts".

## 5. Use the phone app (optional)

The Home Assistant phone app cannot pass the homeserver login. To use it:

1. Turn off [Require login](option:homeassistant.auth.enabled) for Home
   Assistant. Its own login is then the only lock.
2. Under [Reachable from](option:homeassistant.ingress), untick **Internet**
   and keep **Home network** plus [Tailscale](guide:private-traffic-tailscale)
   or [NetBird](guide:private-traffic-netbird) for when you are away. Strangers
   then cannot even see the login page.
3. In Home Assistant, open your profile, then **Security**, and turn on
   two-factor sign-in.
4. Install the app and enter {{service.homeassistant.url}} as the server
   address.

## 6. Check that it works

> [!check] Home Assistant runs
> {{service.homeassistant.url}} opens after the homeserver login and shows your
> dashboard. Switching a light there switches the real light.
> ```neo-check
> docker exec swag curl -sS -o /dev/null -w '%{http_code}\n' http://homeassistant:8123/manifest.json   # 200
> ```

> [!check] The Zigbee stick is there
> Only when you added one: **Zigbee Home Automation** shows as loaded, without
> errors.
> ```neo-check
> docker exec homeassistant sh -c 'ls -l /dev/serial/by-id/ 2>/dev/null || echo "no stick passed"'
> ```

Your devices, automations and their history now live on your server. Keep them
safe with [an offsite backup](guide:offsite-backup).
