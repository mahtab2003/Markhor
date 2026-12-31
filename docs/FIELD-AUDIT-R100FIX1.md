# Text-field audit — r100fix1 (owner item 16)

Rule: date/time/duration/enum/unit/choice fields become
dropdowns/pickers/modals, mac-style; free text only where truly free.
Typed entry remains as a secondary path where it already worked.

## Changed to picker/dropdown
| Surface | Field | Now |
|---|---|---|
| Contacts | Birthday | Date-picker modal ("Pick date…"), typed ISO still accepted, validated |
| Calendar | Date, End date, Repeat until | Date-picker button beside field (Clear for until) |
| Calendar | Start, End | Time-picker button (hour/minute steppers) |
| Reminders | Due date / Due time | Date/time picker buttons on the fields |
| Clock | Alarm time | Time-picker button; writes back in 12h/24h format |
| Mail | IMAP port / SMTP port | Preset dropdown cycling 993/143, 465/587/25 beside typed field |
| Player | Aspect ratio | Menu: Original/Fit/Fill/Stretch/16:9/4:3/21:9 (item 11) |

Already dropdowns/segmented/steppers before this batch (verified):
Calendar calendar/repeat/reminder cycle buttons, Reminders
repeat/every/list/priority, Clock day toggles + sound, Settings
segmented controls, switches, selection modals, sliders/steppers,
accent/colour panels, Player speed/subtitle/audio menus.

## Free text, correctly (with validation where typed)
- Names/titles/notes/search: Calendar title/location/invitees/notes,
  Reminders title/tags, Notes, Contacts name/company/address/notes,
  Mail to/subject/body, TextEdit document, Activity search.
- Secrets: Wi-Fi/hotspot/LUKS/account passwords — never dropdowns.
- Structured free text: DNS server list, proxy host, printer URI,
  hotspot SSID, login greeting, disk label, full/new user name,
  theme preset name, hex colour (beside palette + RGB sliders).
- Contacts phone/email: typed fields with typed placeholders and
  save-time validation naming the bad field (item 13).

## Known remaining plain fields (honest)
- Settings proxy port: numeric typed field (candidate stepper).
- Dynamic wallpaper day/night times live in `wallpapers.toml`
  (note in Settings); no in-Settings time picker yet.
- Clock timer minutes: typed number beside preset buttons.
- Contacts photo path prompt: path typed, not an open panel.
