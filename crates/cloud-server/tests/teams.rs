//! Teams end to end, against the real `folio-cloud --dev` (docs/FOLIO_CLOUD_EQUIPOS.md): three accounts and more, by role;
//! what is taken away is so at once on the server, and the keys follow.

mod common;

use std::time::Duration;

use common::*;
use folio_cloud::plans::{Plan, Text};
use folio_cloud_proto::team::TeamDoc;
use folio_cloud_proto::wire::{self, ClientMsg, Reject, Role, ServerMsg};
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_sync::account::Unlock;
use folio_sync::{Access, AccountError, Team, TeamDid, TeamRole, Transport as _};

const T: Duration = Duration::from_secs(60);
const SPACE: u64 = 40 << 20;

fn why(e: anyhow::Error) -> AccountError {
    e.downcast_ref::<AccountError>().cloned().unwrap_or_else(|| panic!("{e:#}"))
}

fn has_block(c: &Client, page: &str, id: &str) -> bool {
    c.read(|s| s.load_blocks(page).unwrap().iter().any(|b| b.id == id))
}

fn text(t: &str) -> Text {
    Text { es: t.into(), en: t.into() }
}

/// Give `who` a plan that pays for a team.
fn pays(srv: &Server, who: &Client) {
    let db = srv.db();
    let p = Plan { name: text("Team"), space: Some(SPACE), history_days: 30, team: true, ..Default::default() };
    db.set_draft("team", Some(&p)).unwrap();
    db.publish_plans().unwrap();
    db.set_grant(who.account, Some(("team", None))).unwrap();
}

/// The answer to a call made by hand.
async fn call(srv: &Server, who: &Client, method: &'static str, path: &str, body: Vec<u8>) -> (u16, Vec<u8>) {
    let (url, auth) = (format!("{}{path}", srv.base), format!("Bearer {}", who.session));
    tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().new_agent();
        let r = match method {
            "GET" => agent.get(&url).header("Authorization", &auth).call(),
            "PUT" => agent.put(&url).header("Authorization", &auth).send(&body[..]),
            _ => agent.post(&url).header("Authorization", &auth).send(&body[..]),
        }
        .unwrap();
        (r.status().as_u16(), r.into_body().read_to_vec().unwrap())
    })
    .await
    .unwrap()
}

async fn only(c: &Client) -> Team {
    let mut t = c.acct.teams().await.unwrap();
    assert_eq!(t.len(), 1);
    t.remove(0)
}

fn role_of(t: &Team, who: &Client) -> Option<TeamRole> {
    t.people.iter().find(|p| p.account == who.account).map(|p| p.role)
}

async fn comes(team: Uuid, admin: &Client, who: &Client, role: TeamRole) {
    admin.acct.invite_to_team(team, Some(&who.email), role).await.unwrap();
    let got = who.acct.team_invitations().await.unwrap();
    who.acct.accept_team(&got[0]).await.unwrap();
    assert!(admin.acct.settle_teams().await.unwrap());
}

/// A notebook of `c`, moved to the team; the page in it.
async fn gives(c: &mut Client, team: Uuid, name: &str) -> (Uuid, String) {
    c.create_local();
    let page = c.edit(|s| s.create_page(None, name).unwrap().id);
    let nb = c.publish().await;
    c.start(nb).await;
    c.acct.confirm_password(c.password.as_bytes()).await.unwrap();
    c.acct.move_to_team(nb, c.store.as_ref(), team, name, Access::Team, &[]).await.unwrap();
    (nb, page)
}

/// What the server answers to a push made by hand, whatever its Folio would do.
async fn push_by_hand(c: &Client, nb: Uuid, keys: &folio_cloud_proto::NotebookKeys) -> Reject {
    let sealed = seal::seal(Kind::Batch, keys, c.device.signer(), c.device.next_counter().unwrap(), &[], b"anything").unwrap();
    let mut ch = c.t.connect().await.unwrap();
    ch.tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: c.device.id(), session: c.session.clone(), subs: vec![] }).await.unwrap();
    assert!(matches!(ch.rx.recv().await, Some(ServerMsg::Welcome { .. })));
    ch.tx.send(ClientMsg::Push { notebook: nb, batch: sealed }).await.unwrap();
    loop {
        match tokio::time::timeout(T, ch.rx.recv()).await.unwrap() {
            Some(ServerMsg::Rejected { reason, .. }) => return reason,
            Some(ServerMsg::Ack { .. }) => panic!("the server took it"),
            Some(_) => {}
            None => panic!("closed"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_from_beginning_to_end() {
    let mut srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    let mut d = Client::signup(&srv, "dora@example.test", "d").await;

    // Only with a plan for it, and one.
    assert_eq!(why(a.acct.create_team("Casa", "🏠").await.unwrap_err()), AccountError::NoTeamPlan);
    pays(&srv, &a);
    let team = a.acct.create_team("Casa", "🏠").await.unwrap();
    assert_eq!(why(a.acct.create_team("Otra", "").await.unwrap_err()), AccountError::HasTeam);
    let t = only(&a).await;
    assert_eq!((t.name.as_str(), t.icon.as_str(), t.role, t.people.len()), ("Casa", "🏠", TeamRole::Admin, 1));
    assert_eq!((t.quota_bytes, t.per_person, t.editors, t.payer), (SPACE, SPACE, 1, Some(a.account)));
    assert_eq!(why(a.acct.set_team_role(team, a.account, TeamRole::Editor).await.unwrap_err()), AccountError::LastAdmin);

    // By address and by link. Nobody is in until an admin's Folio says so.
    a.acct.invite_to_team(team, Some("Bea@example.test"), TeamRole::Admin).await.unwrap();
    let link = a.acct.invite_to_team(team, None, TeamRole::Editor).await.unwrap();
    let got = b.acct.team_invitations().await.unwrap();
    assert_eq!((got[0].name.as_str(), got[0].icon.as_str(), got[0].from.as_str(), got[0].role), ("Casa", "🏠", "ana@example.test", TeamRole::Admin));
    assert!(c.acct.team_invitations().await.unwrap().is_empty());
    b.acct.accept_team(&got[0]).await.unwrap();
    c.acct.accept_team(&c.acct.team_invitation_of(&link).await.unwrap()).await.unwrap();
    assert!(b.acct.teams().await.unwrap().is_empty());
    assert!(a.acct.settle_teams().await.unwrap());
    assert!(!a.acct.settle_teams().await.unwrap(), "nothing is left to do");
    comes(team, &b, &d, TeamRole::Reader).await;
    let t = only(&c).await;
    assert_eq!([&a, &b, &c, &d].map(|x| role_of(&t, x).unwrap()), [TeamRole::Admin, TeamRole::Admin, TeamRole::Editor, TeamRole::Reader]);
    assert_eq!((t.editors, t.quota_bytes), (3, SPACE * 3), "who only reads adds none");
    assert!(t.pending.is_empty());
    assert!(c.acct.rename_team(team, "Mine", "").await.is_err(), "an editor changes nothing");
    assert!(c.acct.team_activity(team).await.is_err());
    a.acct.rename_team(team, "Taller", "🔧").await.unwrap();
    assert_eq!((only(&d).await.name.as_str(), only(&d).await.icon.as_str()), ("Taller", "🔧"));

    // A moves a notebook in: everybody has it, each with its role, and it takes the team's space.
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Plans").unwrap().id);
    let nb = a.publish().await;
    a.start(nb).await;
    converge(&[&a], nb, T).await;
    let mine = a.acct.info().await.unwrap().used_bytes;
    assert!(mine > 0);
    // (the password proven when making the account is kept in memory only)
    srv.restart();
    assert_eq!(why(a.acct.move_to_team(nb, a.store.as_ref(), team, "Plans", Access::Team, &[]).await.unwrap_err()), AccountError::ConfirmPassword);
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.move_to_team(nb, a.store.as_ref(), team, "Plans", Access::Team, &[]).await.unwrap();
    assert_eq!(a.acct.info().await.unwrap().used_bytes, 0);
    assert!(only(&a).await.used_bytes >= mine);
    for x in [&mut b, &mut c, &mut d] {
        let all = x.acct.notebooks().await.unwrap();
        assert_eq!((all.len(), all[0].name.as_deref(), all[0].owned, all[0].team), (1, Some("Plans"), false, Some(team)));
        x.join(nb).await;
        x.start(nb).await;
    }
    for (x, id) in [(&a, "from-a"), (&b, "from-b"), (&c, "from-c")] {
        x.edit(|s| s.insert_block(&page, None, None, &block(id, "paragraph", "x")).unwrap());
    }
    converge(&[&a, &b, &c, &d], nb, T).await;
    assert!(["from-a", "from-b", "from-c"].iter().all(|i| has_block(&d, &page, i)));
    let s = d.acct.sharing(nb, None).await.unwrap();
    assert_eq!((s.people.len(), s.owned, s.team), (4, false, Some(team)), "the team is not one of the people");
    assert!(a.acct.sharing(nb, a.store.as_ref()).await.unwrap().owned);
    let keys = notebook_keys(&d, nb, 1).await;
    assert_eq!(push_by_hand(&d, nb, &keys).await, Reject::ReadOnly, "a reader writes nothing");
    assert!(c.acct.leave_notebook(nb).await.is_err(), "who is in the team leaves the team");

    // C, an editor, brings another. An admin's Folio finishes it.
    let (nb2, page2) = {
        let mut other = Client::another_device(&srv, &c, "c2").await;
        let r = gives(&mut other, team, "Second").await;
        assert!(a.acct.settle_teams().await.unwrap());
        r
    };
    let mut b2 = Client::another_device(&srv, &b, "b2").await;
    b2.join(nb2).await;
    b2.start(nb2).await;
    assert!(b2.read(|s| s.load_blocks(&page2)).is_ok());
    assert_eq!(only(&d).await.notebooks.len(), 2);

    // Somebody goes: out of both at once, before any key changes; and then new keys, and the rest goes on.
    let old = [(nb, notebook_keys(&c, nb, 1).await), (nb2, notebook_keys(&c, nb2, 1).await)];
    a.acct.remove_from_team(team, c.account).await.unwrap();
    assert!(c.acct.teams().await.unwrap().is_empty() && c.acct.notebooks().await.unwrap().is_empty());
    for (n, old) in old {
        assert!(c.t.roster(n).await.is_err() && c.t.member_keys(n).await.is_err());
        assert_eq!(push_by_hand(&c, n, &old).await, Reject::NotMember);
        let r = a.t.roster(n).await.unwrap();
        let (_, r) = folio_cloud_proto::roster::Roster::peek(&r.roster).unwrap();
        assert_eq!(r.epoch(), 2, "new keys");
        assert_eq!(r.member(&c.account).unwrap().role_now(&r), None);
    }
    a.edit(|s| s.insert_block(&page, None, None, &block("after-c", "paragraph", "x")).unwrap());
    b.edit(|s| s.insert_block(&page, None, None, &block("after-c-b", "paragraph", "x")).unwrap());
    converge(&[&a, &b, &d], nb, T).await;
    assert!(has_block(&d, &page, "after-c") && has_block(&d, &page, "after-c-b") && !has_block(&c, &page, "after-c"));
    assert_eq!(only(&a).await.editors, 2);

    // B stops administrating: the team has another identity, and everybody's notebooks still open.
    let before = TeamDoc::peek(&srv_doc(&srv, team)).unwrap().1;
    a.acct.set_team_role(team, b.account, TeamRole::Editor).await.unwrap();
    let after = TeamDoc::peek(&srv_doc(&srv, team)).unwrap().1;
    assert!(before.owner != after.owner && before.identity != after.identity);
    for n in [nb, nb2] {
        let (_, r) = folio_cloud_proto::roster::Roster::peek(&a.t.roster(n).await.unwrap().roster).unwrap();
        assert_eq!((r.owner, r.epoch()), (after.owner, 3));
    }
    assert!(b.acct.rename_team(team, "No", "").await.is_err());
    assert!(b.acct.set_access(team, nb, Access::TeamRead, &[]).await.is_err());
    b.edit(|s| s.insert_block(&page, None, None, &block("b-still", "paragraph", "x")).unwrap());
    a.edit(|s| s.insert_block(&page, None, None, &block("a-still", "paragraph", "x")).unwrap());
    converge(&[&a, &b, &d], nb, T).await;
    assert!(has_block(&d, &page, "b-still") && has_block(&d, &page, "a-still"));
    // A device that comes now follows the chain.
    let mut d2 = Client::another_device(&srv, &d, "d2").await;
    d2.join(nb).await;
    d2.start(nb).await;
    converge(&[&a, &d2], nb, T).await;

    // Nobody is left to administrate it: neither leaving nor deleting the account.
    assert_eq!(why(a.acct.leave_team(team).await.unwrap_err()), AccountError::LastAdmin);
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    assert_eq!(why(a.acct.delete().await.unwrap_err()), AccountError::LastAdmin);
    assert_eq!(why(a.acct.dissolve_team(team).await.unwrap_err()), AccountError::TeamHasNotebooks);
    // Who may, does, and is out at once; an admin's Folio changes the keys when it sees it.
    d.acct.leave_team(team).await.unwrap();
    assert!(d.t.roster(nb).await.is_err());
    assert!(a.acct.settle_teams().await.unwrap());
    let (_, r) = folio_cloud_proto::roster::Roster::peek(&a.t.roster(nb).await.unwrap().roster).unwrap();
    assert_eq!((r.epoch(), r.member(&d.account).unwrap().role_now(&r)), (4, None));
    assert!(!a.acct.settle_teams().await.unwrap());

    // What happened, for who administrates it.
    let log = a.acct.team_activity(team).await.unwrap();
    let count = |w: TeamDid| log.iter().filter(|e| e.what == w).count();
    assert_eq!([TeamDid::Created, TeamDid::Renamed, TeamDid::Came, TeamDid::Moved, TeamDid::Removed, TeamDid::Role, TeamDid::Left].map(count), [1, 1, 3, 2, 1, 1, 1]);
    let gone = log.iter().find(|e| e.what == TeamDid::Removed).unwrap();
    assert_eq!((gone.who.as_deref(), gone.whom.as_deref()), (Some("ana@example.test"), Some("carlos@example.test")));
    assert!(log.iter().any(|e| e.what == TeamDid::Moved && e.notebook_name.as_deref() == Some("Second") && e.who.as_deref() == Some("carlos@example.test")));

    // One given to B, the other deleted: the team can go.
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.give_from_team(team, nb, b.account).await.unwrap();
    assert!(b.acct.notebooks().await.unwrap().iter().any(|n| n.id == nb && n.owned && n.team.is_none()));
    let log = a.acct.team_activity(team).await.unwrap();
    assert_eq!(log.iter().find(|e| e.what == TeamDid::Given).unwrap().whom.as_deref(), Some("bea@example.test"));
    a.acct.delete_notebook(nb2).await.unwrap();
    assert!(a.acct.team_activity(team).await.unwrap().iter().any(|e| e.what == TeamDid::Deleted && e.notebook_name.as_deref() == Some("Second")));
    a.acct.dissolve_team(team).await.unwrap();
    assert!(b.acct.teams().await.unwrap().is_empty());
    b.edit(|s| s.insert_block(&page, None, None, &block("b-owner", "paragraph", "x")).unwrap());
    converge(&[&a, &b], nb, T).await;
}

fn srv_doc(srv: &Server, team: Uuid) -> Vec<u8> {
    let c = rusqlite::Connection::open(srv.dir.path().join("folio-cloud.db")).unwrap();
    c.query_row("SELECT doc FROM teams WHERE id = ?1", [team.to_string()], |r| r.get(0)).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_enters_a_notebook() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    let mut out = Client::signup(&srv, "olga@example.test", "o").await;
    // On a server of one's own everybody may have teams.
    srv.db().teams_for_all().unwrap();
    let team = a.acct.create_team("Casa", "").await.unwrap();
    a.acct.dissolve_team(a.acct.create_team("Otra", "").await.unwrap()).await.unwrap();
    comes(team, &a, &b, TeamRole::Editor).await;
    comes(team, &a, &c, TeamRole::Editor).await;
    let (nb, page) = gives(&mut a, team, "Secret").await;
    b.join(nb).await;
    b.start(nb).await;
    c.join(nb).await;
    c.start(nb).await;
    converge(&[&a, &b, &c], nb, T).await;

    // Only B: C does not even know its name now.
    a.acct.set_access(team, nb, Access::Listed, &[(a.account, Role::Editor), (b.account, Role::Reader)]).await.unwrap();
    assert!(only(&c).await.notebooks.is_empty() && c.t.roster(nb).await.is_err());
    let t = only(&b).await;
    assert_eq!((t.notebooks[0].name.as_deref(), t.notebooks[0].role, t.notebooks[0].access), (Some("Secret"), Some(Role::Reader), Access::Listed));
    let keys = notebook_keys(&b, nb, 2).await;
    assert_eq!(push_by_hand(&b, nb, &keys).await, Reject::ReadOnly);
    a.acct.name_team_notebook(team, nb, "Hidden").await.unwrap();
    assert_eq!(only(&b).await.notebooks[0].name.as_deref(), Some("Hidden"));
    assert!(!a.acct.settle_teams().await.unwrap());

    // Somebody from outside, by invitation to the notebook, that an admin's Folio lets in.
    a.acct.invite(nb, "Hidden", Some(&out.email), Role::Editor).await.unwrap();
    let i = out.acct.invitations().await.unwrap().remove(0);
    assert_eq!(i.members, 2, "the team is not counted");
    out.acct.accept(&i, None, false).await.unwrap();
    assert!(a.acct.settle_teams().await.unwrap());
    out.join(nb).await;
    out.start(nb).await;
    out.edit(|s| s.insert_block(&page, None, None, &block("from-outside", "paragraph", "x")).unwrap());
    converge(&[&a, &b, &out], nb, T).await;
    assert_eq!(only(&a).await.editors, 4, "who writes from outside counts too");
    assert_eq!(a.acct.sharing(nb, None).await.unwrap().people.len(), 3);

    // Everybody again, to read.
    a.acct.set_access(team, nb, Access::TeamRead, &[(a.account, Role::Editor)]).await.unwrap();
    assert_eq!(only(&c).await.notebooks[0].role, Some(Role::Reader));
    assert_eq!(only(&c).await.notebooks[0].name.as_deref(), Some("Hidden"));
    a.edit(|s| s.insert_block(&page, None, None, &block("later", "paragraph", "x")).unwrap());
    out.edit(|s| s.insert_block(&page, None, None, &block("later-out", "paragraph", "x")).unwrap());
    converge(&[&a, &b, &c, &out], nb, T).await;
    a.acct.remove_member(nb, a.store.as_ref(), out.account).await.unwrap();
    assert!(out.t.roster(nb).await.is_err());
    let log = a.acct.team_activity(team).await.unwrap();
    assert!([TeamDid::Shared, TeamDid::Unshared, TeamDid::Access].iter().all(|w| log.iter().any(|e| e.what == *w)));

    // An account of the team that goes for good leaves it.
    srv.db().purge_account(c.account).unwrap();
    assert!(a.acct.settle_teams().await.unwrap());
    assert_eq!(only(&a).await.people.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_with_a_password() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let c = Client::signup(&srv, "carlos@example.test", "c").await;
    pays(&srv, &a);
    let team = a.acct.create_team("Casa", "").await.unwrap();
    comes(team, &a, &b, TeamRole::Editor).await;
    comes(team, &a, &c, TeamRole::Admin).await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Locked").unwrap().id);
    let (nb, _) = a.publish_with_password(&new_password("a-nb")).await;
    a.start(nb).await;
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.move_to_team(nb, a.store.as_ref(), team, "Locked", Access::Team, &[]).await.unwrap();

    // Each chooses its own. Until then it is only seen.
    let n = only(&b).await.notebooks.remove(0);
    assert!(n.needs_password && n.role.is_none() && n.name.as_deref() == Some("Locked"));
    let pw = new_password("b-nb");
    let rk = b.acct.choose_team_password(nb, pw.as_bytes(), true).await.unwrap().unwrap();
    assert!(only(&b).await.notebooks[0].waiting && b.t.roster(nb).await.is_err());
    assert!(c.acct.settle_teams().await.unwrap(), "any admin's Folio, also one that has not chosen its own");
    assert!(!only(&b).await.notebooks[0].waiting);
    b.join(nb).await;
    b.start(nb).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("from-b", "paragraph", "x")).unwrap());
    converge(&[&a, &b], nb, T).await;
    for unlock in [Unlock::Password(pw.as_bytes()), Unlock::Recovery(&rk)] {
        let mut b2 = Client::another_device(&srv, &b, "b2").await;
        assert_eq!(why(b2.acct.access(nb, None).await.err().unwrap()), AccountError::NeedsNotebookPassword);
        b2.join_with(nb, Some(unlock)).await;
        assert!(has_block(&b2, &page, "from-b"));
    }
    // Nobody pays: what there is stays, and nothing more comes up.
    srv.db().set_grant(a.account, None).unwrap();
    let keys = notebook_keys(&b, nb, 1).await;
    assert!(matches!(push_by_hand(&b, nb, &keys).await, Reject::QuotaExceeded { quota: 0, .. }));
    pays(&srv, &a);
    // C stops administrating: another identity, and A and B go on.
    a.acct.set_team_role(team, c.account, TeamRole::Reader).await.unwrap();
    a.edit(|s| s.insert_block(&page, None, None, &block("after", "paragraph", "x")).unwrap());
    converge(&[&a, &b], nb, T).await;
    // Out and back: with a password chosen again.
    a.acct.set_access(team, nb, Access::Listed, &[(a.account, Role::Editor)]).await.unwrap();
    assert!(b.t.roster(nb).await.is_err());
    a.acct.set_access(team, nb, Access::Team, &[]).await.unwrap();
    assert!(only(&b).await.notebooks[0].needs_password);
    b.acct.choose_team_password(nb, new_password("b-nb-2").as_bytes(), false).await.unwrap();
    assert!(a.acct.settle_teams().await.unwrap());
    assert_eq!(only(&b).await.notebooks[0].role, Some(Role::Editor));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_server_does_not_take() {
    use folio_cloud_proto::account::Identity;
    use folio_cloud_proto::api::{PutTeam, Teams};
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::signup(&srv, "bea@example.test", "b").await;
    let c = Client::signup(&srv, "carlos@example.test", "c").await;
    pays(&srv, &a);
    let team = a.acct.create_team("Casa", "").await.unwrap();
    let put = async |x: &Client, doc: Vec<u8>| call(&srv, x, "PUT", &format!("/teams/{team}"), wire::encode(&PutTeam { doc })).await.0;
    let row = wire::decode::<Teams>(&call(&srv, &a, "GET", "/teams", Vec::new()).await.1).unwrap().teams.remove(0);
    let (_, doc) = TeamDoc::peek(&row.doc).unwrap();
    // Not signed by the team; an older one; from somebody who is not in it.
    let next = doc.next();
    assert_eq!(put(&a, next.sign(doc.owner, &Identity::generate())).await, 400);
    assert_eq!(put(&a, row.doc.clone()).await, 409);
    assert_eq!(put(&b, row.doc.clone()).await, 404);
    // Who is not in it sees nothing.
    for path in ["log", "invites"] {
        let m = if path == "log" { "GET" } else { "POST" };
        let code = call(&srv, &b, m, &format!("/teams/{team}/{path}"), Vec::new()).await.0;
        assert!(matches!(code, 400 | 404), "{path}: {code}");
    }
    // Two admins; one cannot keep the identity when it stops being one: the one who changes it uses a new one, and a
    // notebook somebody else has cannot be read through a team that does not own it.
    comes(team, &a, &b, TeamRole::Admin).await;
    let mut o = Client::signup(&srv, "olga@example.test", "o").await;
    o.create_local();
    let nb = o.publish().await;
    for x in [&a, &c] {
        assert_eq!(call(&srv, x, "GET", &format!("/notebooks/{nb}/team"), Vec::new()).await.0, 403);
        assert!(x.t.roster(nb).await.is_err());
    }
    // Moved without room for it: refused, and nobody's.
    srv.db().set_grant(a.account, None).unwrap();
    assert_eq!((only(&a).await.quota_bytes, only(&a).await.payer), (0, None));
    // B pays from now on.
    pays(&srv, &b);
    assert_eq!((only(&a).await.quota_bytes, only(&a).await.payer), (SPACE * 2, Some(b.account)));
    // The first admin may go now, and the invitations it had sent go on with the other's.
    a.acct.leave_team(team).await.unwrap();
    assert!(b.acct.settle_teams().await.unwrap());
    let t = only(&b).await;
    assert_eq!((t.people.len(), t.role), (1, TeamRole::Admin));
    let now = TeamDoc::peek(&srv_doc(&srv, team)).unwrap().1;
    assert!(now.owner != doc.owner && now.members.len() == 1);
    // And who invites with the identity of now is believed by who comes.
    comes(team, &b, &c, TeamRole::Reader).await;
    assert_eq!(role_of(&only(&c).await, &c), Some(TeamRole::Reader));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn as_many_edit_as_are_paid() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::signup(&srv, "bea@example.test", "b").await;
    let c = Client::signup(&srv, "carlos@example.test", "c").await;
    pays(&srv, &a);
    let db = srv.db();
    db.set_grant(a.account, None).unwrap();
    let seats = |n: u32| {
        let far = folio_log::now_ms() + 86_400_000;
        db.conn().execute("DELETE FROM subscriptions", []).unwrap();
        db.conn().execute("INSERT INTO subscriptions(id, account_id, plan, every, seats, status, cents, next_cents, started, renews, seen_at) VALUES ('sub_x', ?1, 'team', 'month', ?2, 'active', 800, 800, 1, ?3, ?3)", rusqlite::params![a.account.to_string(), n, far]).unwrap();
    };
    seats(2);
    let team = a.acct.create_team("Casa", "").await.unwrap();
    // The space is of what is paid, not of who came.
    let t = only(&a).await;
    assert_eq!((t.editors, t.seats, t.quota_bytes), (1, Some(2), SPACE * 2));
    a.acct.invite_to_team(team, Some(&b.email), TeamRole::Editor).await.unwrap();
    assert_eq!(why(a.acct.invite_to_team(team, None, TeamRole::Editor).await.unwrap_err()), AccountError::NoSeats, "one was already sent");
    b.acct.accept_team(&b.acct.team_invitations().await.unwrap()[0]).await.unwrap();
    assert!(a.acct.settle_teams().await.unwrap());
    // Who only reads takes no seat, until it is to edit.
    comes(team, &a, &c, TeamRole::Reader).await;
    assert_eq!(why(a.acct.set_team_role(team, c.account, TeamRole::Editor).await.unwrap_err()), AccountError::NoSeats);
    seats(3);
    a.acct.set_team_role(team, c.account, TeamRole::Editor).await.unwrap();
    // With fewer paid nobody is put out, and the rest of the team goes on.
    seats(1);
    a.acct.rename_team(team, "Taller", "").await.unwrap();
    let t = only(&a).await;
    assert_eq!((t.editors, t.seats, t.quota_bytes), (3, Some(1), SPACE));
    a.acct.set_team_role(team, c.account, TeamRole::Reader).await.unwrap();
}
