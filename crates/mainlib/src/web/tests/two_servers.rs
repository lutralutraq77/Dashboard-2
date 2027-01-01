//! Two whole servers, one of which shows the other over a real connection.

mod programs;

use axum_server::tls_rustls::RustlsConfig;

use super::*;
use crate::{
    links::State as LinkState,
    servers as files,
    sources::{Reading, Source},
};

/// The containers of nas, or its drives, which cannot be read.
struct Things(&'static str);

impl Source for Things {
    fn name(&self) -> &'static str {
        self.0
    }
    fn metrics(&self) -> &'static [&'static str] {
        &["cpu"]
    }
    fn read(&mut self) -> Result<Reading, String> {
        match self.0 {
            "containers" => Ok(Reading::Ready {
                values: vec![("cpu", 42.0)],
                details: json!([{ "name": "films", "state": "running" }]),
            }),
            "gpus" => Ok(Reading::Absent),
            _ => Err("smartctl is missing".into()),
        }
    }
}

/// `main` shows `nas`, with the view of alex there.
struct Two {
    main: Site,
    nas: Site,
    address: SocketAddr,
    /// Where nas answers. Without it, its connections end.
    open: Option<tokio::runtime::Runtime>,
}

impl Two {
    async fn new() -> Self {
        Self::sharing("").await
    }

    /// `more` is what `mainlib server share` gets besides the name.
    async fn sharing(more: &str) -> Self {
        let (main, mut nas) = (Site::new(), Site::new());
        let all = ["containers", "drives", "gpus"];
        let sources = all.map(|name| Box::new(Things(name)) as Box<dyn Source>);
        Arc::get_mut(&mut nas.app).unwrap().hub = Hub::start(sources.into());
        while json!(nas.app.hub.states(now()))
            .to_string()
            .contains("starting")
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cert::make(&nas.dir, vec!["nas".into()]).unwrap();
        let tls = RustlsConfig::from_config(cert::server_config(&nas.dir).unwrap());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let open = tokio::runtime::Runtime::new().unwrap();
        let service = router(nas.app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        open.spawn(async move {
            let server = axum_server::from_tcp_rustls(listener, tls).unwrap();
            server.serve(service).await
        });
        for site in [&main, &nas] {
            let (linked, shared) = (site.dir.join("servers.yaml"), site.dir.join("shared.yaml"));
            site.app.links.follow(linked, shared);
        }
        let two = Self {
            main,
            nas,
            address,
            open: Some(open),
        };
        two.nas.app.hub.collect(1_000);
        let said = two.tool(&two.nas, &format!("share box{more}"));
        two.nas.app.links.refresh();
        let line = said.split_once("sudo mainlib server ").unwrap().1;
        let line = line.lines().next().unwrap().replace("add box", "add nas");
        let said = two.tool(&two.main, &line);
        assert!(said.contains("nas is linked. It answered as box"), "{said}");
        two.main.app.links.refresh();
        two.until(LinkState::Up).await;
        two
    }

    fn switch_off(&mut self) {
        self.open.take().unwrap().shutdown_background();
    }

    /// `mainlib server …` on one of the two.
    fn tool(&self, site: &Site, line: &str) -> String {
        let here = files::Here {
            linked: files::File::linked(site.dir.join("servers.yaml")),
            shared: files::File::shared(site.dir.join("shared.yaml")),
            tls: &site.dir,
            hostname: "box".into(),
            config: (*site.app.config.current()).clone(),
            user: Some("alex".into()),
            address: Some(self.address.to_string()),
            agents: line.contains("--agents").then(|| "alex".into()),
            allow_once: line.contains("--allow-once"),
        };
        let words = line.split(' ').filter(|word| !word.starts_with("--"));
        let words: Vec<_> = words.map(str::to_string).collect();
        tokio::task::block_in_place(|| files::tool(&here, &words, |_| true)).unwrap()
    }

    /// Waits until main sees nas in this state.
    async fn until(&self, state: LinkState) {
        let far = self.main.app.links.find("nas").unwrap();
        for _ in 0..500 {
            if far.look(|copy| copy.state) == state {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("nas never was {state:?}");
    }

    async fn ask(&self, cookie: &str, path: &str) -> (u16, Value) {
        let (parts, answer) = self.main.send(request("GET", path, cookie, "")).await;
        (parts.status.as_u16(), answer)
    }

    /// The key that main has for nas, as it is sent.
    fn bearer(&self) -> String {
        let far = self.main.app.links.find("nas").unwrap();
        let key = files::Key::read(&far.server.key).unwrap();
        format!("Bearer {}", key.secret)
    }
}

impl Drop for Two {
    fn drop(&mut self) {
        if self.open.is_some() {
            self.switch_off();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_readings_of_a_linked_server_reach_the_page() {
    let two = Two::new().await;
    let cookie = two.main.cookie("alex").await;
    two.main.app.hub.collect(2_000);
    let mut page = live(&two.main, &cookie, "events?since=0&linked=nas:0").await;
    let first = read_until(&mut page, r#""at":[1000]"#).await;
    let servers = first.split(r#""topic":"servers""#).next().unwrap();
    assert!(first.contains(r#""name":"nas""#), "{first}");
    assert!(first.contains(r#""state":"up""#), "{first}");
    assert!(!servers.contains(r#""server":"nas""#), "{first}");

    // Each new one passes through, marked as one of that server.
    two.nas.app.hub.collect(3_000);
    let new = read_until(&mut page, r#""seq":3000"#).await;
    assert!(new.contains(r#""server":"nas""#), "{new}");
    assert!(new.contains(r#""type":"reading""#), "{new}");

    // A page that comes back only gets what it missed.
    let mut again = live(&two.main, &cookie, "events?since=0&linked=nas:1000,x:1,y").await;
    let missed = read_until(&mut again, r#""seq":3000,"server":"nas""#).await;
    assert!(!missed.contains(r#""at":[1000"#), "{missed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_was_taken_back_ends_the_link_until_it_is_there_again() {
    let two = Two::new().await;
    let cookie = two.main.cookie("alex").await;
    let mut page = live(&two.main, &cookie, "events?since=0").await;
    read_until(&mut page, r#""state":"up""#).await;
    let shared = two.nas.dir.join("shared.yaml");
    let text = fs::read_to_string(&shared).unwrap();
    two.tool(&two.nas, "unshare box");
    two.nas.app.links.refresh();
    two.nas.app.hub.collect(3_000);
    two.until(LinkState::Down).await;
    let said = read_until(&mut page, r#""state":"down""#).await;
    assert!(said.contains("This key does not work."), "{said}");
    let (status, answer) = two
        .ask(&cookie, "/api/servers/nas/states?of=containers&from=0")
        .await;
    assert_eq!((status, &answer["code"]), (503, &json!("server_offline")));
    assert_eq!(answer["server"], "nas");

    // A page that opens now gets its state, and none of its last readings.
    let mut late = live(&two.main, &cookie, "events?since=0").await;
    let seen = read_until(&mut late, r#""state":"down""#).await;
    assert!(!seen.contains(r#""server":"nas""#), "{seen}");

    fs::write(&shared, text).unwrap();
    two.nas.app.links.refresh();
    two.until(LinkState::Up).await;
    read_until(&mut page, r#""state":"up""#).await;

    // Whoever may no longer sign in there takes the link along.
    let without = SETTINGS.replace("[alex, sam]", "[sam]");
    fs::write(two.nas.dir.join("config.yaml"), without).unwrap();
    two.nas.app.config.refresh();
    two.nas.app.hub.collect(5_000);
    two.until(LinkState::Down).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_switched_off_is_not_offline_at_once() {
    let mut two = Two::new().await;
    two.switch_off();
    let far = two.main.app.links.find("nas").unwrap();
    for _ in 0..100 {
        if far.look(|copy| copy.problem.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(far.look(|copy| copy.problem.is_some()));
    assert_eq!(far.look(|copy| copy.state), LinkState::Up);
    // What is asked of it now says why it fails.
    let cookie = two.main.cookie("alex").await;
    let (status, answer) = two
        .ask(&cookie, "/api/servers/nas/states?of=containers&from=0")
        .await;
    assert_eq!(status, 503, "{answer}");
    assert_eq!(answer["error"], "nas does not answer.");
    assert!(
        answer["hint"]
            .as_str()
            .unwrap()
            .starts_with("It cannot be reached"),
        "{answer}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_asks_a_linked_server_only_what_looks() {
    let two = Two::new().await;
    let alex = two.main.cookie("alex").await;
    let sam = two.main.cookie("sam").await;
    let history = "/api/servers/nas/metrics?name=cpu&from=0&to=9000";
    let (status, answer) = two.ask(&alex, history).await;
    assert_eq!((status, &answer["ok"]), (200, &json!(true)), "{answer}");
    assert_eq!(answer["points"][0][0], 1_000);
    assert_eq!(two.ask("", history).await.0, 401);
    for (path, status) in [
        ("states?of=containers&from=0", 200),
        ("happened?from=0", 200),
        ("sessions", 403),
        ("account", 403),
        ("dashboards", 403),
        ("actions", 403),
        ("metrics?name=nothing&from=0&to=1", 404),
    ] {
        let (got, answer) = two.ask(&alex, &format!("/api/servers/nas/{path}")).await;
        assert_eq!(got, status, "{path}: {answer}");
    }
    let wrong = "/api/servers/nas/metrics?name=nothing&from=0&to=1";
    let words = two.ask(&alex, wrong).await.1["error"].clone();
    assert!(words.as_str().unwrap().starts_with("nas: "), "{words}");
    let (status, answer) = two.ask(&alex, "/api/servers/tower/metrics").await;
    assert_eq!((status, &answer["field"]), (404, &json!("server")));

    // The log there is that of alex, so only alex reads it here.
    two.nas.cookie("alex").await;
    let (status, log) = two.ask(&alex, "/api/servers/nas/log").await;
    assert_eq!(status, 200, "{log}");
    assert!(log["lines"].to_string().contains("alex"), "{log}");
    assert_eq!(two.ask(&sam, "/api/servers/nas/log").await.0, 403);
    assert_eq!(
        two.ask(&sam, "/api/servers/nas/states?of=containers&from=0")
            .await
            .0,
        200
    );

    // Not everything at once.
    let all = u32::try_from(defaults::LINK_REQUESTS).unwrap();
    let room = two.main.app.link_requests.clone().acquire_many_owned(all);
    let _room = room.await;
    let (status, answer) = two.ask(&alex, history).await;
    assert_eq!(status, 503);
    assert!(answer["error"].as_str().unwrap().contains("Too much"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_a_server_opens_nothing_else() {
    let two = Two::new().await;
    let bearer = two.bearer();
    let with = async |method: &str, path: &str, key: &str| {
        let body = match path {
            "/api/actions" => {
                json!({ "id": "from-a-server", "op": "server.reboot", "confirm": true })
            }
            "/api/choices" => json!({}),
            _ => json!({ "text": "state" }),
        };
        let wanted = request(method, path, "", &body.to_string());
        let wanted = with_header(wanted, header::AUTHORIZATION, key);
        let (parts, answer) = two.nas.send(wanted).await;
        (parts.status.as_u16(), answer)
    };
    let (status, about) = with("GET", "/api/link", &bearer).await;
    assert_eq!((status, &about["user"]), (200, &json!("alex")));
    assert_eq!(about["system"]["hostname"], "box");
    assert_eq!(with("GET", "/api/link", "Bearer 0123").await.0, 401);
    for (method, path) in [
        ("GET", "/api/account"),
        ("GET", "/api/dashboards"),
        ("GET", "/api/servers/nas/states"),
        ("GET", "/api/actions?of=server:"),
        ("POST", "/api/actions"),
        ("POST", "/api/commands"),
        ("POST", "/api/dashboards"),
        ("PUT", "/api/choices"),
    ] {
        let (status, answer) = with(method, path, &bearer).await;
        assert!(
            matches!(status, 401 | 403),
            "{method} {path} gave {status}: {answer}"
        );
    }
    // Nor does a cookie open what is for servers.
    let cookie = two.nas.cookie("alex").await;
    let path = "/api/link";
    assert_eq!(two.nas.status("GET", path, &cookie).await, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dashboards_for_two_servers_come_with_the_link() {
    let two = Two::new().await;
    start_files(&two.main);
    let cookie = two.main.cookie("alex").await;
    let sides = async || {
        // The list is what a page asks for first. It also puts the right ones in place.
        let (_, list) = two.ask(&cookie, "/api/dashboards").await;
        let (_, first) = two.ask(&cookie, "/api/dashboards/overview").await;
        (
            list["dashboards"][0]["name"].clone(),
            first["layout"]["columns"].clone(),
        )
    };
    let (name, columns) = sides().await;
    assert_eq!(name, "Overview");
    assert_eq!(columns[1]["rows"][0]["server"], "linked", "{columns}");
    two.tool(&two.main, "remove nas");
    two.main.app.links.refresh();
    let (_, columns) = sides().await;
    assert!(!columns.to_string().contains("linked"), "{columns}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mistake_in_the_list_of_servers_is_a_notice() {
    let two = Two::new().await;
    fs::write(two.main.dir.join("servers.yaml"), "version: 2\n").unwrap();
    two.main.app.links.refresh();
    let cookie = two.main.cookie("alex").await;
    let mut page = live(&two.main, &cookie, "events?since=0").await;
    read_until(&mut page, "about linked servers has a mistake").await;
    read_until(&mut page, r#""name":"nas""#).await;
}

/// A command that alex types on the page of main.
async fn says(two: &Two, cookie: &str, text: &str) -> (u16, Value) {
    let body = json!({ "text": text }).to_string();
    let wanted = request("POST", "/api/commands", cookie, &body);
    let (parts, answer) = two.main.send(wanted).await;
    (parts.status.as_u16(), answer)
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_look_at_a_linked_server() {
    let two = Two::new().await;
    let cookie = two.main.cookie("alex").await;
    let (_, all) = says(&two, &cookie, "servers").await;
    let all = &all["servers"];
    assert_eq!(all[0]["name"], "box");
    assert_eq!(
        (&all[0]["this_server"], &all[1]["this_server"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        (&all[1]["name"], &all[1]["answers"]),
        (&json!("nas"), &json!(true))
    );
    assert_eq!(all[1]["dashboard"], format!("https://{}", two.address));

    let (_, state) = says(&two, &cookie, "state server=nas").await;
    assert_eq!(
        (&state["server"], &state["time"]),
        (&json!("nas"), &json!(1_000))
    );
    assert_eq!(state["readings"]["cpu"], 42.0);
    let problem = json!([{ "source": "drives", "error": "smartctl is missing" }]);
    assert_eq!(state["problems"], problem);
    let (_, list) = says(&two, &cookie, "list containers server=nas").await;
    assert_eq!(
        (&list["count"], &list["list"][0]["name"]),
        (&json!(1), &json!("films"))
    );
    let (_, one) = says(&two, &cookie, "get container films server=nas").await;
    assert_eq!(one["thing"]["state"], "running");
    assert_eq!(one["actions"], json!([]));
    let (_, none) = says(&two, &cookie, "list gpus server=nas").await;
    assert_eq!(none["count"], 0, "{none}");
    let hour_ago = now() - 60_000;
    two.nas.app.hub.collect(hour_ago);
    let (_, history) = says(&two, &cookie, "history cpu server=nas").await;
    assert_eq!(
        history["points"].as_array().unwrap().last().unwrap()[1],
        42.0,
        "{history}"
    );

    for (text, status, words) in [
        ("get container web server=nas", 404, "There is no container"),
        ("list drives server=nas", 503, "smartctl is missing"),
        ("list vms server=nas", 503, "not known"),
        ("list things server=nas", 400, "no such kind"),
        ("state server=tower", 404, "no linked server"),
    ] {
        let (got, answer) = says(&two, &cookie, text).await;
        assert_eq!(got, status, "{text}: {answer}");
        assert!(answer.to_string().contains(words), "{text}: {answer}");
    }
    // Nothing is changed there, and nobody may think that it was.
    let (status, answer) = says(&two, &cookie, "do container.stop films server=nas").await;
    assert_eq!(status, 400, "{answer}");

    two.tool(&two.nas, "unshare box");
    two.nas.app.links.refresh();
    two.nas.app.hub.collect(hour_ago + 1);
    two.until(LinkState::Down).await;
    let (status, answer) = says(&two, &cookie, "state server=nas").await;
    assert_eq!((status, &answer["code"]), (503, &json!("server_offline")));
    let (_, all) = says(&two, &cookie, "servers").await;
    assert_eq!(all["servers"][1]["answers"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_choose_and_swap_the_servers_of_a_dashboard() {
    let two = Two::new().await;
    start_files(&two.main);
    let cookie = two.main.cookie("alex").await;
    let text = "new-dashboard Both\nrows:\n  - type: audit\n  - columns:\n    - {type: audit}\n    - rows:\n      - {type: chart, metrics: [cpu], server: nas}\n      - {type: system, server: linked}\n";
    let (status, answer) = says(&two, &cookie, text).await;
    assert_eq!(status, 200, "{answer}");
    let old = two.ask(&cookie, "/api/dashboards/both").await.1;
    let old = old["text"].as_str().unwrap();
    let (status, answer) = says(&two, &cookie, &format!("apply both\n{old}# Mine\n")).await;
    assert_eq!(status, 200, "{answer}");
    let read = async || two.ask(&cookie, "/api/dashboards/both").await.1;
    for (word, show) in [
        ("nas", json!("nas")),
        ("BOX", json!("this")),
        ("this", json!("this")),
        ("all", Value::Null),
    ] {
        let (status, answer) = says(&two, &cookie, &format!("show both {word}")).await;
        assert_eq!(status, 200, "{word}: {answer}");
        let now = read().await;
        assert_eq!(now["show"], show, "{word}");
        let text = now["text"].as_str().unwrap();
        assert!(text.contains("# Mine"), "{text}");
        assert_eq!(text.matches("show:").count(), usize::from(!show.is_null()));
    }
    let (status, answer) = says(&two, &cookie, "show both tower").await;
    assert_eq!(status, 404, "{answer}");

    let (status, answer) = says(&two, &cookie, "swap-servers both").await;
    assert_eq!(status, 200, "{answer}");
    let sides = read().await["layout"]["rows"][1]["columns"].clone();
    assert_eq!(
        (&sides[0]["rows"][1]["server"], &sides[1]["type"]),
        (&json!("linked"), &json!("audit"))
    );
    let (status, answer) = says(&two, &cookie, "swap-servers live").await;
    assert_eq!(status, 400, "{answer}");
}

/// Both have the plugin "notes", and nas lets main use what belongs to alex there.
async fn with_notes(more: &str, open: bool) -> (Two, Arc<super::plugins::Notes>) {
    let two = Two::sharing(more).await;
    super::plugins::add_notes(&two.main, false);
    let program = super::plugins::add_notes(&two.nas, open);
    let shares = more.contains("--agents");
    for _ in 0..500 {
        // The next round of the link says which plugins there are.
        two.nas.app.hub.collect(now());
        let far = two.main.app.links.find("nas").unwrap();
        if !shares || far.look(|copy| copy.about["agents"]["plugins"] == json!(["notes"])) {
            return (two, program);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("nas never said that it has notes");
}

async fn ask_notes(two: &Two, cookie: &str, what: &str, body: Value) -> (u16, Value) {
    let path = format!("/api/plugins/notes/{what}");
    let wanted = request("POST", &path, cookie, &body.to_string());
    let (parts, answer) = two.main.send(wanted).await;
    (parts.status.as_u16(), answer)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_uses_a_plugin_on_the_other_server_as_the_person_of_the_key() {
    let (two, _) = with_notes(" --agents --allow-once", true).await;
    let alex = two.main.cookie("alex").await;
    let sam = two.main.cookie("sam").await;
    let forged = json!({ "do": "add", "id": "n1", "once": "x", "user": "root",
        "via": { "server": "forged", "allow": false } });
    let body = json!({ "request": forged, "server": "nas" });
    let (status, answer) = ask_notes(&two, &alex, "ask", body.clone()).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer["from"],
        json!({ "user": "alex", "by": { "kind": "person", "name": "alex" },
            "via": { "server": "box", "allow": true } })
    );
    // What was asked arrives unchanged.
    assert_eq!(answer["got"], forged);

    // A file comes through this server too.
    let give = json!({ "request": { "do": "give", "size": 10 }, "server": "nas" });
    let (status, answer) = ask_notes(&two, &alex, "download", give).await;
    assert_eq!(status, 200, "{answer}");
    let ticket = answer["download"].as_str().unwrap();
    let path = format!("/api/plugins/notes/download/{ticket}");
    let (_, bytes) = super::plugins::fetch(&two.main, &alex, &path).await;
    assert_eq!(bytes.unwrap(), b"0123456789");

    // A refusal comes back as it is.
    let refuse = json!({ "request": { "do": "refuse" }, "server": "nas" });
    let (status, answer) = ask_notes(&two, &alex, "ask", refuse).await;
    let same = json!({ "ok": false, "error": "No.", "hint": "Ask again." });
    assert_eq!((status, answer), (400, same));

    let tile = json!({ "tile": "last", "settings": { "note": "n1" }, "server": "nas" });
    let (status, answer) = ask_notes(&two, &alex, "tile", tile).await;
    assert_eq!((status, &answer["got"]["tile"]), (200, &json!("last")));
    assert_eq!(answer["from"]["via"]["server"], "box");
    let other = json!({ "tile": "other", "settings": {}, "server": "nas" });
    assert_eq!(ask_notes(&two, &alex, "tile", other).await.0, 404);

    // It is written down where it was done, with where it came from.
    let there = two.nas.cookie("alex").await;
    let (_, log) = two.nas.send(request("GET", "/api/log", &there, "")).await;
    let lines = log["lines"].as_array().unwrap();
    let line = lines.iter().find(|one| one["action"] == "Notes: add");
    let line = line.unwrap_or_else(|| panic!("{log}"));
    assert_eq!(
        (&line["via"], &line["target"]),
        (&json!("server box"), &json!("n1"))
    );
    let (_, log) = two.main.send(request("GET", "/api/log", &alex, "")).await;
    assert!(!log.to_string().contains("Notes"), "{log}");

    // Someone else here cannot use what belongs to alex there, even with the same plugin.
    let settings = two.main.app.plugins.places.settings_of("notes");
    let both = fs::read_to_string(&settings)
        .unwrap()
        .replace("[alex]", "[alex, sam]");
    assert!(both.contains("sam"), "{both}");
    fs::write(&settings, both).unwrap();
    two.main.app.plugins.refresh();
    let (status, answer) = ask_notes(&two, &sam, "ask", body.clone()).await;
    assert_eq!(
        (status, &answer["field"]),
        (403, &json!("server")),
        "{answer}"
    );
    let mine = json!({ "request": {} });
    assert_eq!(ask_notes(&two, &sam, "ask", mine).await.0, 200);
    assert_eq!(ask_notes(&two, "", "ask", body).await.0, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_stay_closed_unless_the_key_and_the_program_open_them() {
    let (two, _) = with_notes("", true).await;
    let alex = two.main.cookie("alex").await;
    let body = json!({ "request": {}, "server": "nas" });
    let (status, answer) = ask_notes(&two, &alex, "ask", body.clone()).await;
    assert_eq!(status, 403, "{answer}");
    assert_eq!(answer["error"], "nas does not share its agents.");
    // The other server refuses too, whatever this one thinks.
    for path in ["ask", "tile"] {
        let body = match path {
            "ask" => json!({ "request": {} }),
            _ => json!({ "tile": "last", "settings": {} }),
        };
        let path = format!("/api/link/plugins/notes/{path}");
        let wanted = request("POST", &path, "", &body.to_string());
        let wanted = with_header(wanted, header::AUTHORIZATION, &two.bearer());
        assert_eq!(two.nas.send(wanted).await.0.status, 403, "{path}");
        let cookie = two.nas.cookie("alex").await;
        let wanted = request("POST", &path, &cookie, &body.to_string());
        assert_eq!(two.nas.send(wanted).await.0.status, 401, "{path}");
    }

    let (two, _) = with_notes(" --agents", false).await;
    let alex = two.main.cookie("alex").await;
    let (status, answer) = ask_notes(&two, &alex, "ask", body.clone()).await;
    assert_eq!(status, 400, "{answer}");
    let words = "This plugin cannot be used from another server.";
    assert_eq!(answer["error"], words);

    // The person may no longer sign in there.
    let without = SETTINGS.replace("[alex, sam]", "[sam]");
    fs::write(two.nas.dir.join("config.yaml"), without).unwrap();
    two.nas.app.config.refresh();
    let (status, answer) = ask_notes(&two, &alex, "ask", body).await;
    assert_eq!((status, &answer["code"]), (503, &json!("server_offline")));
}

#[tokio::test(flavor = "multi_thread")]
async fn events_end_when_the_key_is_given_to_someone_else() {
    let (two, program) = with_notes(" --agents", true).await;
    let settings = two.nas.app.plugins.places.settings_of("notes");
    let both = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, both.replace("[alex]", "[alex, sam]")).unwrap();
    two.nas.app.plugins.refresh();
    let cookie = two.main.cookie("alex").await;
    let path = "plugins/notes/events?since=0&server=nas";
    let mut page = live(&two.main, &cookie, path).await;
    read_until(&mut page, r#""type":"again""#).await;

    let shared = two.nas.dir.join("shared.yaml");
    let text = fs::read_to_string(&shared).unwrap();
    assert!(text.contains("agents: alex"), "{text}");
    fs::write(&shared, text.replace("agents: alex", "agents: sam")).unwrap();
    two.nas.app.links.refresh();
    tokio::time::sleep(Duration::from_secs(5)).await;
    program.0.push("note", json!({ "id": "secret of alex" }));
    let mut said = Vec::new();
    let rest = tokio::io::AsyncReadExt::read_to_end(&mut page, &mut said);
    let ended = tokio::time::timeout(Duration::from_secs(10), rest).await;
    assert!(ended.is_ok(), "the events went on");
    assert!(!String::from_utf8_lossy(&said).contains("secret"));
}

#[tokio::test(flavor = "multi_thread")]
async fn events_of_a_plugin_come_from_both_servers() {
    let (mut two, program) = with_notes(" --agents", true).await;
    let cookie = two.main.cookie("alex").await;
    let path = "plugins/notes/events?since=0&server=nas";
    let mut page = live(&two.main, &cookie, path).await;
    let first = read_until(&mut page, r#""type":"again""#).await;
    // Longer than the silence that would end it.
    tokio::time::sleep(defaults::LINK_SILENCE + Duration::from_secs(1)).await;
    program.0.push("note", json!({ "id": "n1" }));
    let new = read_until(&mut page, r#""type":"note""#).await;
    assert!(new.contains(r#""id":"n1""#), "{new}");
    // What only says that the other side is there stays between the servers.
    assert!(!first.contains("{}") && !new.contains("{}"), "{new}");

    // When the page goes, so does its connection to nas.
    let used = |site: &Site| {
        let pages = site.app.plugin_pages.lock().unwrap();
        let free = pages.values().map(|places| places.available_permits());
        defaults::PLUGIN_PAGES - free.min().unwrap_or(defaults::PLUGIN_PAGES)
    };
    assert_eq!((used(&two.main), used(&two.nas)), (1, 1));
    drop(page);
    for _ in 0..500 {
        if (used(&two.main), used(&two.nas)) == (0, 0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!((used(&two.main), used(&two.nas)), (0, 0));

    // A server that is gone ends the events, and the page tries again.
    let mut page = live(&two.main, &cookie, path).await;
    read_until(&mut page, r#""type":"again""#).await;
    two.switch_off();
    let ended = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let mut piece = [0; 256];
            if tokio::io::AsyncReadExt::read(&mut page, &mut piece)
                .await
                .unwrap_or(0)
                == 0
            {
                return;
            }
        }
    });
    ended.await.expect("the events went on");
}
