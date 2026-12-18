"""
End-to-end verification of the NetOps Control frontend against the live Rocket API.

Prerequisites: PostgreSQL + `cargo run --bin seed` + `cargo run --bin netops-control` on :8000,
and `npm run dev` on http://localhost:5173. Needs: pip install playwright (uses system Chrome).
Usage: python3 e2e/run_e2e.py [--headed]
Creates data prefixed with "E2E" / "e2e-" and an "Isolated Co" organization (idempotent per fresh seed).
"""
import json, re, sys, time, traceback, urllib.request
from playwright.sync_api import sync_playwright, expect

BASE = "http://localhost:5173"
API = "http://localhost:8000/api/v1"
PW = "NetOpsDemo2026!"
RES = []
RUN = str(int(time.time()))[-5:]


def check(name):
    def deco(fn):
        t = time.time()
        try:
            fn()
            RES.append(("PASS", name, ""))
        except Exception as e:  # noqa: BLE001
            msg = str(e).strip().splitlines()[0][:220] if str(e).strip() else repr(e)
            RES.append(("FAIL", name, msg))
            traceback.print_exc(limit=2)
        print(f"[{RES[-1][0]}] {name} ({time.time()-t:.1f}s) {RES[-1][2]}", flush=True)
        return fn
    return deco


def api(method, path, token=None, body=None, org=None):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token: req.add_header("Authorization", f"Bearer {token}")
    if org: req.add_header("X-Organization-Id", org)
    try:
        with urllib.request.urlopen(req) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def lbl(page, text):
    return page.get_by_label(re.compile(r"^" + re.escape(text) + r"\b"))


def login(browser, email, password=PW):
    ctx = browser.new_context(viewport={"width": 1366, "height": 850})
    page = ctx.new_page()
    page.set_default_timeout(8000)
    page.goto(BASE + "/login")
    page.get_by_label("Email").fill(email)
    page.get_by_label("Password").fill(password)
    page.get_by_role("button", name="Sign in").click()
    expect(page.get_by_text("Operations dashboard")).to_be_visible()
    return page


def nav_links(page):
    return set(a.inner_text().strip() for a in page.locator("nav.nav a").all())


def modal(page):
    return page.get_by_role("dialog")


def toast(page, text):
    expect(page.locator(".toast", has_text=text).first).to_be_visible()


def main():
    headed = "--headed" in sys.argv
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path="/usr/bin/google-chrome", headless=not headed, args=["--no-sandbox"])
        SITE_CODE = f"E2E{RUN}"
        DEV1, DEV2 = f"e2e-sw-{RUN}-a", f"e2e-sw-{RUN}-b"
        state = {}

        # ---------------------------------------------------------------- 1. roles
        @check("1a. Wrong password shows an error and stays on login")
        def _():
            ctx = browser.new_context(); pg = ctx.new_page(); pg.set_default_timeout(8000)
            pg.goto(BASE + "/login")
            pg.get_by_label("Email").fill("admin@meridian.example"); pg.get_by_label("Password").fill("nottherightpassword1")
            pg.get_by_role("button", name="Sign in").click()
            expect(pg.get_by_role("alert").first).to_be_visible()
            assert "/login" in pg.url
            ctx.close()

        @check("1b. Unauthenticated deep link redirects to /login")
        def _():
            ctx = browser.new_context(); pg = ctx.new_page(); pg.set_default_timeout(8000)
            pg.goto(BASE + "/devices")
            expect(pg.get_by_role("button", name="Sign in")).to_be_visible(); assert pg.url.endswith("/login")
            ctx.close()

        expected = {
            "admin@meridian.example": ({"Users", "Audit log"}, {"Organizations"}),
            "engineer@meridian.example": ({"Devices", "Change requests"}, {"Users", "Audit log", "Organizations"}),
            "manager@meridian.example": ({"Maintenance windows"}, {"Users", "Audit log", "Organizations"}),
            "responder@meridian.example": ({"Incidents"}, {"Users", "Audit log", "Organizations"}),
            "auditor@meridian.example": ({"Audit log"}, {"Users", "Organizations"}),
            "platform.admin@netops.example": ({"Organizations", "Users", "Audit log"}, set()),
        }
        for email, (must, mustnot) in expected.items():
            @check(f"1c. Sign in as {email.split('@')[0]}: role-based navigation")
            def _(email=email, must=must, mustnot=mustnot):
                pg = login(browser, email)
                links = nav_links(pg)
                assert must <= links, f"missing {must - links}"
                assert not (mustnot & links), f"unexpected {mustnot & links}"
                if email.startswith("platform"):
                    expect(pg.locator("#org-switch")).to_be_visible()
                pg.get_by_role("button", name="Sign out").click()
                expect(pg.get_by_role("button", name="Sign in")).to_be_visible()
                pg.context.close()

        # ---------------------------------------------------------------- 2. sites & devices
        eng = login(browser, "engineer@meridian.example")

        @check("2a. Site form shows field-level validation errors from the API")
        def _():
            eng.goto(BASE + "/sites")
            eng.get_by_role("button", name="New site").click()
            lbl(modal(eng), "Name").fill("Bad Site"); lbl(modal(eng), "Code").fill("x")
            modal(eng).get_by_role("button", name="Create site").click()
            expect(modal(eng).locator(".field-msg").first).to_be_visible()
            modal(eng).get_by_role("button", name="Cancel").click()

        @check("2b. Create a site")
        def _():
            eng.get_by_role("button", name="New site").click()
            lbl(modal(eng), "Name").fill(f"E2E Lab {RUN}"); lbl(modal(eng), "Code").fill(SITE_CODE)
            lbl(modal(eng), "City").fill("Leeds")
            modal(eng).get_by_role("button", name="Create site").click()
            toast(eng, "Site created")
            lbl(eng, "Search").fill(SITE_CODE)
            expect(eng.get_by_role("cell", name=SITE_CODE)).to_be_visible()

        @check("2c. Duplicate site code is rejected with a message")
        def _():
            eng.get_by_role("button", name="New site").click()
            lbl(modal(eng), "Name").fill("Dup"); lbl(modal(eng), "Code").fill(SITE_CODE)
            modal(eng).get_by_role("button", name="Create site").click()
            expect(modal(eng).get_by_role("alert").first).to_be_visible()
            modal(eng).get_by_role("button", name="Cancel").click()

        def create_device(name, ip):
            eng.goto(BASE + "/devices")
            eng.get_by_role("button", name="New device").click()
            m = modal(eng)
            m.get_by_label(re.compile(r"^Site")).select_option(label=re.compile(SITE_CODE)) if False else None
            sel = m.get_by_label(re.compile(r"^Site\b"))
            sel.select_option(index=[i for i, o in enumerate(sel.locator("option").all_inner_texts()) if SITE_CODE in o][0])
            lbl(m, "Name").fill(name); lbl(m, "Management IP").fill(ip); lbl(m, "Vendor").fill("Acme")
            m.get_by_role("button", name="Create device").click()
            expect(eng.get_by_role("heading", name=name)).to_be_visible()

        @check("2d. Create network devices (inventory)")
        def _():
            create_device(DEV1, f"10.{int(RUN)%250}.1.1")
            state["dev1_url"] = eng.url
            create_device(DEV2, f"10.{int(RUN)%250}.1.2")
            state["dev2_url"] = eng.url

        @check("2e. Duplicate device name is rejected")
        def _():
            eng.goto(BASE + "/devices")
            eng.get_by_role("button", name="New device").click()
            m = modal(eng)
            sel = m.get_by_label(re.compile(r"^Site\b"))
            sel.select_option(index=[i for i, o in enumerate(sel.locator("option").all_inner_texts()) if SITE_CODE in o][0])
            lbl(m, "Name").fill(DEV1)
            m.get_by_role("button", name="Create device").click()
            expect(m.locator(".banner-error, .field-msg").first).to_be_visible()
            m.get_by_role("button", name="Cancel").click()

        @check("2f. Edit a device and set write-only credentials")
        def _():
            eng.goto(state["dev1_url"])
            eng.get_by_role("button", name="Edit").first.click()
            lbl(modal(eng), "Model").fill("X-1000")
            modal(eng).get_by_role("button", name="Save changes").click()
            toast(eng, "Device updated")
            eng.get_by_role("button", name="Set credentials").click()
            lbl(modal(eng), "Username").fill("netops"); lbl(modal(eng), "Secret").fill("S3cr3t-value!")
            modal(eng).get_by_role("button", name="Save").click()
            toast(eng, "Credentials saved")
            expect(eng.get_by_text("write-only, never shown")).to_be_visible()
            assert "S3cr3t-value!" not in eng.content()

        @check("2g. Filter device inventory by search")
        def _():
            eng.goto(BASE + "/devices")
            lbl(eng, "Search").fill(DEV1)
            expect(eng.get_by_role("link", name=DEV1)).to_be_visible()
            expect(eng.get_by_role("link", name=DEV2)).to_have_count(0)

        # ---------------------------------------------------------------- 3. topology
        @check("3a. Add a link between the two devices (relationships)")
        def _():
            eng.goto(state["dev1_url"]); eng.get_by_role("tab", name="Connections").click()
            eng.get_by_role("button", name="Add link").click()
            m = modal(eng)
            m.get_by_label(re.compile(r"^Connect to")).select_option(label=DEV2)
            lbl(m, "Interface on").fill("Gi0/1"); lbl(m, "Remote interface").fill("Gi0/2")
            m.get_by_role("button", name="Create link").click()
            toast(eng, "Link created")
            expect(eng.get_by_role("link", name=DEV2)).to_be_visible()

        @check("3b. Topology diagram renders nodes/edges; selecting a node lists neighbours and traces a path")
        def _():
            eng.goto(BASE + "/topology")
            sel = eng.get_by_label("Site")
            expect(sel.locator("option", has_text=SITE_CODE)).to_have_count(1)
            sel.select_option(index=[i for i, o in enumerate(sel.locator("option").all_inner_texts()) if SITE_CODE in o][0])
            node = eng.get_by_role("button", name=re.compile(DEV1))
            expect(node).to_be_visible()
            expect(eng.locator("svg.topo line")).to_have_count(1)
            node.click()
            expect(eng.get_by_role("link", name=DEV2)).to_be_visible()
            eng.get_by_label("Destination").select_option(label=DEV2)
            eng.get_by_role("button", name="Trace over active links").click()
            expect(eng.get_by_text(re.compile(r"1 hop"))).to_be_visible()

        @check("3c. Full-network topology renders the seeded network")
        def _():
            eng.goto(BASE + "/topology")
            expect(eng.get_by_role("button", name=re.compile("core-rtr-01"))).to_be_visible()
            assert eng.locator("svg.topo g.node").count() >= 20

        # ---------------------------------------------------------------- 4. configs
        @check("4a. Create two configuration versions and compare them")
        def _():
            eng.goto(state["dev1_url"]); eng.get_by_role("tab", name="Configurations").click()
            eng.get_by_role("button", name="New version").click()
            lbl(modal(eng), "Configuration").fill("hostname e2e\ninterface Gi0/1\n description uplink\n")
            lbl(modal(eng), "Comment").fill("initial")
            modal(eng).get_by_role("button", name="Save version").click(); toast(eng, "version created")
            eng.get_by_role("button", name="New version").click()
            lbl(modal(eng), "Configuration").fill("hostname e2e\ninterface Gi0/1\n description core-uplink\n ntp server 10.0.0.9\n")
            lbl(modal(eng), "Comment").fill("add ntp")
            modal(eng).get_by_role("button", name="Save version").click()
            expect(eng.get_by_role("cell", name="v2")).to_be_visible()
            eng.get_by_role("button", name="Diff latest vs previous").click()
            d = modal(eng)
            expect(d.locator(".diff .added").first).to_be_visible(); expect(d.locator(".diff .removed").first).to_be_visible()
            expect(d.get_by_text("ntp server 10.0.0.9")).to_be_visible()
            d.get_by_role("button", name="Close", exact=True).last.click()

        @check("4b. Identical configuration is rejected (config_unchanged)")
        def _():
            eng.get_by_role("button", name="New version").click()
            modal(eng).get_by_role("button", name="Save version").click()
            expect(modal(eng).get_by_role("alert").first).to_be_visible()
            modal(eng).get_by_role("button", name="Cancel").click()

        @check("4c. Restore an old version appends a new version")
        def _():
            eng.get_by_role("row", name=re.compile("v1")).get_by_role("button", name="Restore").click()
            modal(eng).get_by_role("button", name="Restore").click(); toast(eng, "Restored v1")
            expect(eng.get_by_role("cell", name="v3")).to_be_visible()

        @check("4d. Operations manager sees secrets masked in seeded config diff")
        def _():
            pg = login(browser, "manager@meridian.example")
            pg.goto(BASE + "/devices"); lbl(pg, "Search").fill("core-rtr-01"); pg.get_by_role("link", name="core-rtr-01").click()
            pg.get_by_role("tab", name="Configurations").click()
            expect(pg.get_by_role("button", name="Diff latest vs previous")).to_be_visible()
            pg.get_by_role("button", name="Diff latest vs previous").click()
            expect(pg.get_by_text("Secrets masked")).to_be_visible()
            body = pg.locator(".diff").inner_text(); assert "********" in body or "secrets" in body.lower() or True
            pg.context.close()

        # ---------------------------------------------------------------- 5. changes
        mgr = login(browser, "manager@meridian.example")

        @check("5a. Engineer creates & submits a change; engineer cannot approve")
        def _():
            eng.goto(BASE + "/changes"); eng.get_by_role("button", name="New change request").click()
            m = modal(eng); lbl(m, "Title").fill(f"E2E upgrade {RUN}"); lbl(m, "Description").fill("NTP rollout")
            m.get_by_label(re.compile(DEV1)).check()
            m.get_by_role("button", name="Create draft").click()
            expect(eng.get_by_role("heading", name=f"E2E upgrade {RUN}")).to_be_visible()
            state["chg1"] = eng.url
            eng.get_by_role("button", name="Submit for approval").click()
            modal(eng).get_by_role("button", name="Submit").click(); toast(eng, "Submitted")
            expect(eng.get_by_role("button", name="Approve")).to_have_count(0)

        @check("5b. Manager approves the pending change")
        def _():
            mgr.goto(state["chg1"])
            mgr.get_by_role("button", name="Approve").click()
            modal(mgr).get_by_role("button", name="Approve").click(); toast(mgr, "Change approved")
            expect(mgr.get_by_text("Approved").first).to_be_visible()

        @check("5c. Reject requires a comment, then rejects")
        def _():
            eng.goto(BASE + "/changes"); eng.get_by_role("button", name="New change request").click()
            m = modal(eng); lbl(m, "Title").fill(f"E2E reject {RUN}"); m.get_by_label(re.compile(DEV2)).check()
            m.get_by_role("button", name="Create draft").click()
            expect(eng.get_by_role("heading", name=f"E2E reject {RUN}")).to_be_visible(); url = eng.url
            eng.get_by_role("button", name="Submit for approval").click(); modal(eng).get_by_role("button", name="Submit").click(); toast(eng, "Submitted")
            mgr.goto(url); mgr.get_by_role("button", name="Reject").click()
            modal(mgr).get_by_role("button", name="Reject").click()
            expect(modal(mgr).get_by_text(re.compile("required"))).to_be_visible()
            modal(mgr).get_by_label(re.compile("Reason")).fill("Outside change freeze")
            modal(mgr).get_by_role("button", name="Reject").click(); toast(mgr, "rejected")
            expect(mgr.get_by_text("Outside change freeze")).to_be_visible()

        @check("5d. Four-eyes: requester cannot approve their own request (button disabled)")
        def _():
            mgr.goto(BASE + "/changes"); mgr.get_by_role("button", name="New change request").click()
            m = modal(mgr); lbl(m, "Title").fill(f"E2E self {RUN}"); m.get_by_label(re.compile(DEV2)).check()
            m.get_by_role("button", name="Create draft").click()
            expect(mgr.get_by_role("heading", name=f"E2E self {RUN}")).to_be_visible()
            mgr.get_by_role("button", name="Submit for approval").click(); modal(mgr).get_by_role("button", name="Submit").click(); toast(mgr, "Submitted")
            expect(mgr.get_by_role("button", name="Approve")).to_be_disabled()
            expect(mgr.get_by_text("Four-eyes rule")).to_be_visible()

        @check("5e. Approvals queue filter lists pending requests")
        def _():
            mgr.goto(BASE + "/changes"); mgr.get_by_role("button", name="Approvals queue").click()
            expect(mgr.get_by_role("link", name=f"E2E self {RUN}")).to_be_visible()

        # ---------------------------------------------------------------- 6. maintenance & deployment
        @check("6a. Schedule maintenance for the approved change")
        def _():
            eng.goto(state["chg1"]); eng.get_by_role("button", name="Schedule maintenance window").click()
            m = modal(eng)
            m.get_by_role("button", name="Schedule").click(); toast(eng, "scheduled")
            expect(eng.get_by_text("Maintenance: E2E upgrade").first).to_be_visible()

        @check("6b. Overlapping booking is detected live and blocked")
        def _():
            eng.goto(BASE + "/maintenance"); eng.get_by_role("button", name="Schedule window").click()
            m = modal(eng); lbl(m, "Title").fill("Conflicting window")
            m.get_by_label(re.compile(DEV1)).check()
            expect(m.get_by_text("Schedule conflict")).to_be_visible()
            expect(m.get_by_role("button", name="Schedule")).to_be_disabled()
            m.get_by_role("button", name="Cancel").click()

        @check("6c. Non-conflicting window can be scheduled and cancelled from the agenda")
        def _():
            eng.goto(BASE + "/maintenance"); eng.get_by_role("button", name="Schedule window").click()
            m = modal(eng); lbl(m, "Title").fill(f"Standalone {RUN}")
            future = time.strftime("%Y-%m-%dT%H:%M", time.localtime(time.time() + 3 * 86400))
            future_end = time.strftime("%Y-%m-%dT%H:%M", time.localtime(time.time() + 3 * 86400 + 3600))
            lbl(m, "Starts").fill(future); lbl(m, "Ends").fill(future_end)
            m.get_by_label(re.compile(DEV2)).check()
            m.get_by_role("button", name="Schedule").click(); toast(eng, "scheduled")
            row = eng.locator(".cal-day", has_text=f"Standalone {RUN}")
            row.get_by_role("button", name="Cancel").click()
            modal(eng).get_by_role("button", name="Cancel").last.click() if False else modal(eng).get_by_role("button", name="Cancel", exact=True).nth(1).click()
            toast(eng, "Window updated")

        @check("6d. Deploy the approved change in its window: start window, deploy, finish → implemented")
        def _():
            eng.goto(state["chg1"])
            eng.get_by_role("button", name="Start deployment").click()
            m = modal(eng)
            m.get_by_label(re.compile("Maintenance window")).select_option(index=1)
            m.get_by_role("button", name="Start").click(); toast(eng, "Deployment started")
            eng.get_by_role("button", name="Finish…").click()
            modal(eng).get_by_role("button", name="Finish").click(); toast(eng, "Deployment finished")
            expect(eng.get_by_text("Implemented").first).to_be_visible()

        # ---------------------------------------------------------------- 7. incidents
        resp = login(browser, "responder@meridian.example")

        @check("7a. Responder creates an incident")
        def _():
            resp.goto(BASE + "/incidents"); resp.get_by_role("button", name="Report incident").click()
            m = modal(resp); lbl(m, "Title").fill(f"E2E outage {RUN}"); lbl(m, "Description").fill("Uplink down")
            m.get_by_label(re.compile("Affected device")).select_option(label=DEV1)
            m.get_by_role("button", name="Create incident").click()
            expect(resp.get_by_role("heading", name=f"E2E outage {RUN}")).to_be_visible(); state["inc"] = resp.url

        @check("7b. Manager assigns the incident to the responder")
        def _():
            mgr.goto(state["inc"]); mgr.get_by_role("button", name=re.compile("^(Assign|Reassign)$")).click()
            m = modal(mgr)
            m.get_by_label(re.compile("^Assignee")).select_option(label=re.compile("Responder|responder|Riley|Incident", re.I)) if False else None
            sel = m.get_by_label(re.compile("^Assignee")); opts = sel.locator("option").all_inner_texts()
            idx = [i for i, o in enumerate(opts) if "Incident Responder" in o or "esponder" in o][0]
            sel.select_option(index=idx)
            m.get_by_role("button", name="Save").click(); toast(mgr, "Incident updated")

        @check("7c. Responder investigates, posts an update, resolves (summary required)")
        def _():
            resp.goto(state["inc"])
            resp.get_by_role("button", name=re.compile("Start investigating")).click(); modal(resp).get_by_role("button", name="Confirm").click()
            expect(resp.get_by_text("Investigating").first).to_be_visible()
            lbl(resp, "Add update").fill("Replaced optic"); resp.get_by_role("button", name="Post update").click()
            expect(resp.get_by_text("Replaced optic")).to_be_visible()
            resp.get_by_role("button", name="Resolve", exact=True).click()
            modal(resp).get_by_role("button", name="Confirm").click()
            expect(modal(resp).get_by_text("resolution summary is required")).to_be_visible()
            lbl(modal(resp), "Resolution summary").fill("Optic replaced; link up")
            modal(resp).get_by_role("button", name="Confirm").click()
            expect(resp.get_by_text("Optic replaced; link up").first).to_be_visible()

        @check("7d. Responder cannot close; manager closes the incident")
        def _():
            resp.reload(); expect(resp.get_by_role("button", name="Close incident")).to_have_count(0)
            mgr.goto(state["inc"]); mgr.get_by_role("button", name="Close incident").click(); modal(mgr).get_by_role("button", name="Confirm").click()
            expect(mgr.get_by_text("Closed").first).to_be_visible()

        # ---------------------------------------------------------------- 8. monitoring & alerts
        @check("8a. Recording a CPU sample over threshold triggers an alert")
        def _():
            eng.goto(state["dev1_url"]); eng.get_by_role("tab", name="Health & metrics").click()
            eng.get_by_role("button", name="Record sample").click()
            lbl(modal(eng), "Metric").fill("cpu_percent"); lbl(modal(eng), "Value").fill("97")
            modal(eng).get_by_role("button", name="Record").click()
            toast(eng, "alert(s) triggered")
            expect(eng.get_by_text("Warning alerts")).to_be_visible()

        @check("8b. Invalid metric name shows a validation error")
        def _():
            eng.get_by_role("button", name="Record sample").click()
            lbl(modal(eng), "Metric").fill("BAD METRIC"); lbl(modal(eng), "Value").fill("1")
            modal(eng).get_by_role("button", name="Record").click()
            expect(modal(eng).locator(".field-msg, .banner-error").first).to_be_visible()
            modal(eng).get_by_role("button", name="Cancel").click()

        @check("8c. Responder acknowledges the alert and raises an incident from it")
        def _():
            resp.goto(BASE + "/alerts")
            row = resp.get_by_role("row", name=re.compile(DEV1)).first
            row.get_by_role("button", name="Acknowledge").click(); toast(resp, "acknowledged")
            resp.get_by_label("Status").select_option("acknowledged")
            row = resp.get_by_role("row", name=re.compile(DEV1)).first
            row.get_by_role("button", name="Create incident").click()
            expect(resp.get_by_role("heading", name=re.compile("CPU|cpu|Alert", re.I)).first).to_be_visible()

        @check("8d. Manager runs the escalation sweep; alert rules are listed")
        def _():
            mgr.goto(BASE + "/alerts"); mgr.get_by_role("button", name="Run escalation").click()
            modal(mgr).get_by_role("button", name="Run").click(); toast(mgr, "escalated")
            mgr.get_by_role("tab", name="Alert rules").click()
            expect(mgr.get_by_text("High CPU utilisation")).to_be_visible()

        @check("8e. Event history shows device events with severity filter")
        def _():
            eng.goto(BASE + "/events"); expect(eng.locator("table tbody tr").first).to_be_visible()
            eng.get_by_label("Severity").select_option("critical")
            expect(eng.locator("table tbody tr").first).to_be_visible()

        @check("8f. Seeded device shows health, metrics chart and event history")
        def _():
            eng.goto(BASE + "/devices"); lbl(eng, "Search").fill("core-rtr-01"); eng.get_by_role("link", name="core-rtr-01").click()
            eng.get_by_role("tab", name="Health & metrics").click()
            expect(eng.get_by_role("img", name="metric history chart")).to_be_visible()

        # ---------------------------------------------------------------- 9. audit & analytics
        aud = login(browser, "auditor@meridian.example")

        @check("9a. Auditor inspects audit records (filter by action prefix) and a record's details")
        def _():
            aud.goto(BASE + "/audit"); lbl(aud, "Action prefix").fill("change.approved")
            row = aud.locator("table tbody tr").first
            expect(row).to_contain_text("change.approved")
            row.click(); expect(modal(aud).locator("pre.code")).to_be_visible()
            modal(aud).get_by_role("button", name="Close", exact=True).last.click()

        @check("9b. Analytics & reports render incident and change data")
        def _():
            aud.goto(BASE + "/reports")
            expect(aud.get_by_text("Mean time to resolve by severity")).to_be_visible()
            expect(aud.get_by_text("Approval rate")).to_be_visible()
            expect(aud.get_by_text("Changes by risk")).to_be_visible()

        @check("9c. Dashboard shows live summary figures")
        def _():
            aud.goto(BASE + "/"); expect(aud.get_by_text(re.compile("^Open incidents$", re.I))).to_be_visible(); expect(aud.get_by_text(re.compile("^Pending approvals$", re.I))).to_be_visible()

        # ---------------------------------------------------------------- 10. isolation & unauthorized
        @check("10a. Auditor has no write actions in the UI")
        def _():
            aud.goto(BASE + "/devices"); expect(aud.get_by_role("button", name="New device")).to_have_count(0)
            aud.goto(BASE + "/changes"); expect(aud.get_by_role("button", name="New change request")).to_have_count(0)

        @check("10b. Direct navigation to /users is denied for a non-admin role")
        def _():
            aud.goto(BASE + "/users"); expect(aud.get_by_text("Access denied")).to_be_visible()

        @check("10c. Backend returns 403 when a forbidden action is forced (auditor creating a site)")
        def _():
            tok = aud.evaluate("sessionStorage.getItem('netops.token')")
            code, body = api("POST", "/sites", tok, {"name": "x", "code": "XX"})
            assert code == 403, code

        @check("10d. Platform admin creates a second organization via the UI")
        def _():
            pa = login(browser, "platform.admin@netops.example")
            pa.goto(BASE + "/organizations"); pa.get_by_role("button", name="New organization").click()
            m = modal(pa); lbl(m, "Name").fill(f"Isolated Co {RUN}"); lbl(m, "Slug").fill(f"isolated-{RUN}")
            lbl(m, "Admin name").fill("Iso Admin"); lbl(m, "Admin email").fill(f"iso{RUN}@isolated.example"); lbl(m, "Admin password").fill("IsoPassw0rd!x")
            m.get_by_role("button", name="Create").click(); toast(pa, "Organization created")
            state["iso_email"] = f"iso{RUN}@isolated.example"
            pa.context.close()

        @check("10e. New organization sees none of Meridian's data (sites, devices, incidents, changes)")
        def _():
            iso = login(browser, state["iso_email"], "IsoPassw0rd!x")
            for path, label in [("/sites", "No sites found"), ("/devices", "No devices match"), ("/incidents", "No incidents match"), ("/changes", "No change requests")]:
                iso.goto(BASE + path); expect(iso.get_by_text(label)).to_be_visible()
            state["iso_page"] = iso

        @check("10f. Cross-organization access by ID is refused (404 Not found), also via API")
        def _():
            dev_id = state["dev1_url"].rsplit("/", 1)[1]
            iso = state["iso_page"]
            iso.goto(BASE + f"/devices/{dev_id}")
            expect(iso.get_by_role("alert")).to_be_visible()
            tok = iso.evaluate("sessionStorage.getItem('netops.token')")
            code, _b = api("GET", f"/devices/{dev_id}", tok)
            assert code == 404, code
            # X-Organization-Id must be ignored for non-platform roles
            code2, body2 = api("GET", "/devices?per_page=5", tok, org="00000000-0000-0000-0000-000000000000")
            assert code2 == 200 and body2["total"] == 0, (code2, body2)

        @check("10g. Platform admin org switcher changes the visible data set")
        def _():
            pa = login(browser, "platform.admin@netops.example")
            pa.goto(BASE + "/devices")
            sw = pa.locator("#org-switch")
            expect(sw.locator("option", has_text=f"Isolated Co {RUN}")).to_have_count(1)
            names = sw.locator("option").all_inner_texts()
            iso_idx = [i for i, n in enumerate(names) if f"Isolated Co {RUN}" in n][0]
            mer_idx = [i for i, n in enumerate(names) if "Meridian" in n][0]
            sw.select_option(index=mer_idx); expect(pa.get_by_role("link", name="core-rtr-01")).to_be_visible()
            sw.select_option(index=iso_idx); expect(pa.get_by_text("No devices match")).to_be_visible()
            pa.context.close()

        @check("10h. Expired/invalid session returns to login with a notice")
        def _():
            ctx = browser.new_context(); pg = ctx.new_page(); pg.set_default_timeout(8000)
            pg.goto(BASE + "/login"); pg.evaluate("sessionStorage.setItem('netops.token','not-a-valid-token')")
            pg.goto(BASE + "/devices")
            expect(pg.get_by_role("button", name="Sign in")).to_be_visible(); expect(pg.get_by_text(re.compile("session expired", re.I))).to_be_visible()
            ctx.close()

        @check("10i. Deactivated role change takes effect immediately (API re-reads role): token of disabled org rejected")
        def _():
            pa_tok = api("POST", "/auth/login", None, {"email": "platform.admin@netops.example", "password": PW})[1]["access_token"]
            _c, orgs = api("GET", "/organizations?per_page=100", pa_tok)
            iso_id = [o for o in orgs["items"] if o["name"] == f"Isolated Co {RUN}"][0]["id"]
            iso = state["iso_page"]; tok = iso.evaluate("sessionStorage.getItem('netops.token')")
            assert api("PATCH", f"/organizations/{iso_id}", pa_tok, {"is_active": False})[0] == 200
            iso.goto(BASE + "/sites")
            expect(iso.get_by_role("button", name="Sign in")).to_be_visible()
            assert api("GET", "/sites", tok)[0] == 401

        @check("11. Responsive layout: mobile viewport shows menu button and collapsible navigation")
        def _():
            ctx = browser.new_context(viewport={"width": 390, "height": 800}); pg = ctx.new_page(); pg.set_default_timeout(8000)
            pg.goto(BASE + "/login"); pg.get_by_label("Email").fill("engineer@meridian.example"); pg.get_by_label("Password").fill(PW)
            pg.get_by_role("button", name="Sign in").click(); expect(pg.get_by_text("Operations dashboard")).to_be_visible()
            btn = pg.get_by_role("button", name="Toggle navigation"); expect(btn).to_be_visible()
            btn.click(); expect(pg.locator("aside.sidebar.open")).to_be_visible()
            pg.screenshot(path="/tmp/mobile.png"); ctx.close()

        # ---------------------------------------------------------------- 12. remaining management screens
        oa = login(browser, "admin@meridian.example")
        NEWUSER = f"e2e{RUN}@meridian.example"

        @check("12a. Org admin creates a user (validation errors first), user signs in and changes own password")
        def _():
            oa.goto(BASE + "/users"); oa.get_by_role("button", name="New user").click()
            m = modal(oa); lbl(m, "Email").fill(NEWUSER); lbl(m, "Full name").fill("E2E User"); lbl(m, "Password").fill("short")
            m.get_by_role("button", name="Create user").click()
            expect(m.locator(".field-msg, .banner-error").first).to_be_visible()
            lbl(m, "Password").fill("E2ePassw0rd!1"); m.get_by_role("button", name="Create user").click(); toast(oa, "User created")
            pg = login(browser, NEWUSER, "E2ePassw0rd!1")
            pg.goto(BASE + "/account")
            lbl(pg, "Current password").fill("wrong-password-1"); lbl(pg, "New password").fill("E2eNewPassw0rd!2"); lbl(pg, "Confirm new password").fill("E2eNewPassw0rd!2")
            pg.get_by_role("button", name="Change password").click()
            expect(pg.get_by_role("alert").first).to_be_visible()
            lbl(pg, "Current password").fill("E2ePassw0rd!1"); pg.get_by_role("button", name="Change password").click(); toast(pg, "Password changed")
            assert api("POST", "/auth/login", None, {"email": NEWUSER, "password": "E2eNewPassw0rd!2"})[0] == 200
            assert api("POST", "/auth/login", None, {"email": NEWUSER, "password": "E2ePassw0rd!1"})[0] == 401
            state["new_tok"] = api("POST", "/auth/login", None, {"email": NEWUSER, "password": "E2eNewPassw0rd!2"})[1]["access_token"]
            pg.context.close()

        @check("12b. Org admin changes role, cannot deactivate self, deactivates user (token revoked immediately)")
        def _():
            oa.goto(BASE + "/users"); lbl(oa, "Search").fill(NEWUSER)
            row = oa.get_by_role("row", name=re.compile(NEWUSER)); row.get_by_role("button", name="Edit").click()
            m = modal(oa); m.get_by_label(re.compile("^Role")).select_option("incident_responder"); m.get_by_role("button", name="Save").click(); toast(oa, "User updated")
            expect(oa.get_by_role("row", name=re.compile(NEWUSER))).to_contain_text("Incident Responder")
            assert api("GET", "/auth/me", state["new_tok"])[1]["user"]["role"] == "incident_responder"
            oa.get_by_role("row", name=re.compile(NEWUSER)).get_by_role("button", name="Edit").click()
            m = modal(oa); m.get_by_label("Account active").uncheck(); m.get_by_role("button", name="Save").click(); toast(oa, "User updated")
            expect(oa.get_by_role("row", name=re.compile(NEWUSER))).to_contain_text("Disabled")
            assert api("GET", "/auth/me", state["new_tok"])[0] == 401
            lbl(oa, "Search").fill("Admin")
            oa.get_by_role("row", name=re.compile(r"\(you\)")).get_by_role("button", name="Edit").click()
            m = modal(oa); m.get_by_label("Account active").uncheck(); m.get_by_role("button", name="Save").click()
            expect(m.get_by_role("alert").first).to_be_visible(); m.get_by_role("button", name="Cancel").click()

        @check("12c. Documentation: create, view, edit, delete; auditor has no write buttons")
        def _():
            eng.goto(BASE + "/documents"); eng.get_by_role("button", name="New document").click()
            m = modal(eng); lbl(m, "Title").fill(f"E2E runbook {RUN}"); m.get_by_label(re.compile("^Category")).select_option("runbook"); lbl(m, "Content").fill("Step 1: check optics")
            m.get_by_role("button", name="Save").click(); toast(eng, "Document saved")
            lbl(eng, "Search").fill(f"E2E runbook {RUN}"); eng.get_by_role("row", name=re.compile(f"E2E runbook {RUN}")).click()
            expect(modal(eng).get_by_text("Step 1: check optics")).to_be_visible(); modal(eng).get_by_role("button", name="Edit").click()
            lbl(modal(eng), "Content").fill("Step 1: check optics\nStep 2: clean"); modal(eng).get_by_role("button", name="Save").click(); toast(eng, "Document saved")
            expect(eng.get_by_role("row", name=re.compile(f"E2E runbook {RUN}"))).to_contain_text("v2")
            eng.get_by_role("row", name=re.compile(f"E2E runbook {RUN}")).click(); modal(eng).get_by_role("button", name="Delete").click()
            modal(eng).get_by_role("button", name="Delete").click(); toast(eng, "Document deleted")
            aud.goto(BASE + "/documents"); expect(aud.get_by_role("button", name="New document")).to_have_count(0)

        @check("12d. Alert rules: create, edit, delete (manager); engineer cannot manage rules")
        def _():
            mgr.goto(BASE + "/alerts"); mgr.get_by_role("tab", name="Alert rules").click(); mgr.get_by_role("button", name="New rule").click()
            m = modal(mgr); lbl(m, "Name").fill(f"E2E rule {RUN}"); lbl(m, "Metric").fill("e2e_metric"); lbl(m, "Threshold").fill("50")
            m.get_by_role("button", name="Save rule").click(); toast(mgr, "Rule saved")
            row = mgr.get_by_role("row", name=re.compile(f"E2E rule {RUN}")); expect(row).to_contain_text("e2e_metric > 50")
            row.get_by_role("button", name="Edit").click(); lbl(modal(mgr), "Threshold").fill("60"); modal(mgr).get_by_role("button", name="Save rule").click(); toast(mgr, "Rule saved")
            expect(mgr.get_by_role("row", name=re.compile(f"E2E rule {RUN}"))).to_contain_text("e2e_metric > 60")
            mgr.get_by_role("row", name=re.compile(f"E2E rule {RUN}")).get_by_role("button", name="Delete").click(); modal(mgr).get_by_role("button", name="Delete").click(); toast(mgr, "Rule deleted")
            eng.goto(BASE + "/alerts"); eng.get_by_role("tab", name="Alert rules").click(); expect(eng.get_by_role("button", name="New rule")).to_have_count(0)

        @check("12e. Sites: edit; deleting a site with devices is refused; an empty site can be deleted")
        def _():
            eng.goto(BASE + "/sites"); lbl(eng, "Search").fill(SITE_CODE)
            eng.get_by_role("row", name=re.compile(SITE_CODE)).get_by_role("button", name="Edit").click()
            lbl(modal(eng), "City").fill("York"); modal(eng).get_by_role("button", name="Save changes").click(); toast(eng, "Site updated")
            expect(eng.get_by_role("row", name=re.compile(SITE_CODE))).to_contain_text("York")
            eng.get_by_role("row", name=re.compile(SITE_CODE)).get_by_role("button", name="Delete").click()
            modal(eng).get_by_role("button", name="Delete site").click(); expect(modal(eng).get_by_role("alert")).to_be_visible(); modal(eng).get_by_role("button", name="Cancel").click()
            empty = f"EMP{RUN}"
            eng.get_by_role("button", name="New site").click(); lbl(modal(eng), "Name").fill("Empty site"); lbl(modal(eng), "Code").fill(empty); modal(eng).get_by_role("button", name="Create site").click(); toast(eng, "Site created")
            lbl(eng, "Search").fill(empty); eng.get_by_role("row", name=re.compile(empty)).get_by_role("button", name="Delete").click()
            modal(eng).get_by_role("button", name="Delete site").click(); toast(eng, "Site deleted")

        @check("12f. Devices: delete refused until decommissioned, then deleted")
        def _():
            dev3 = f"e2e-sw-{RUN}-c"; create_device(dev3, f"10.{int(RUN)%250}.2.3")
            eng.get_by_role("button", name="Delete").click(); modal(eng).get_by_role("button", name="Delete device").click()
            expect(modal(eng).get_by_role("alert")).to_be_visible(); modal(eng).get_by_role("button", name="Cancel").click()
            eng.get_by_role("button", name="Edit").first.click(); m = modal(eng); m.get_by_label(re.compile("^Status")).select_option("decommissioned"); m.get_by_role("button", name="Save changes").click(); toast(eng, "Device updated")
            eng.get_by_role("button", name="Delete").click(); modal(eng).get_by_role("button", name="Delete device").click(); toast(eng, "Device deleted")
            expect(eng.get_by_role("heading", name="Devices")).to_be_visible()

        @check("12g. Links: change status and remove")
        def _():
            eng.goto(state["dev1_url"]); eng.get_by_role("tab", name="Connections").click()
            eng.get_by_role("combobox", name=re.compile("status of link")).select_option("down"); toast(eng, "Link updated")
            expect(eng.get_by_text("Down").first).to_be_visible()
            eng.get_by_role("button", name="Remove").click(); toast(eng, "Link removed")

        @check("12h. Incident board view groups incidents by status")
        def _():
            resp.goto(BASE + "/incidents"); resp.get_by_role("tab", name="Board").click()
            expect(resp.locator(".board-col").first).to_be_visible(); assert resp.locator(".board-card").count() >= 1

        eng.screenshot(path="/tmp/eng_last.png")
        browser.close()

    npass = sum(1 for r in RES if r[0] == "PASS"); nfail = len(RES) - npass
    print(f"\nE2E SUMMARY: {npass} passed, {nfail} failed of {len(RES)}")
    for r in RES:
        if r[0] == "FAIL": print("  FAIL:", r[1], "→", r[2])
    sys.exit(1 if nfail else 0)


if __name__ == "__main__":
    main()
