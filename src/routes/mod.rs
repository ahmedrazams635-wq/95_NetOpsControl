//! Route modules. Every business endpoint lives under `/api/v1`; health probes are at the root.
use rocket::{routes, Build, Rocket};

pub mod accounts;
pub mod changes;
pub mod configs;
pub mod incidents;
pub mod inventory;
pub mod maintenance;
pub mod monitoring;
pub mod reports;
pub mod system;
pub mod workspace;

pub fn mount(rocket: Rocket<Build>) -> Rocket<Build> {
    rocket
        .mount(
            "/",
            routes![system::health, system::ready, system::preflight],
        )
        .mount(
            "/api/v1",
            routes![
                accounts::login,
                accounts::me,
                accounts::change_password,
                accounts::create_org,
                accounts::list_orgs,
                accounts::current_org,
                accounts::update_org,
                accounts::create_user,
                accounts::list_users,
                accounts::get_user,
                accounts::update_user,
                inventory::create_site,
                inventory::list_sites,
                inventory::get_site,
                inventory::update_site,
                inventory::delete_site,
                inventory::create_device,
                inventory::list_devices,
                inventory::get_device,
                inventory::update_device,
                inventory::delete_device,
                inventory::put_credentials,
                inventory::get_credentials,
                inventory::create_link,
                inventory::list_links,
                inventory::update_link,
                inventory::delete_link,
                inventory::topology,
                inventory::neighbors,
                inventory::topology_path,
                configs::create_config,
                configs::list_configs,
                configs::latest_config,
                configs::diff_configs,
                configs::get_config,
                configs::restore_config,
                changes::create_change,
                changes::list_changes,
                changes::get_change,
                changes::update_change,
                changes::submit_change,
                changes::approve_change,
                changes::reject_change,
                changes::cancel_change,
                changes::start_deployment,
                changes::finish_deployment,
                changes::list_deployments,
                maintenance::check_conflicts,
                maintenance::create_window,
                maintenance::list_windows,
                maintenance::get_window,
                maintenance::start_window,
                maintenance::complete_window,
                maintenance::cancel_window,
                incidents::create_incident,
                incidents::list_incidents,
                incidents::get_incident,
                incidents::update_incident,
                incidents::transition_incident,
                incidents::comment_incident,
                monitoring::ingest_metrics,
                monitoring::list_metrics,
                monitoring::device_health,
                monitoring::create_event,
                monitoring::list_events,
                monitoring::create_rule,
                monitoring::list_rules,
                monitoring::update_rule,
                monitoring::delete_rule,
                monitoring::list_alerts,
                monitoring::get_alert,
                monitoring::ack_alert,
                monitoring::resolve_alert,
                monitoring::escalate_alerts,
                monitoring::alert_to_incident,
                workspace::create_doc,
                workspace::list_docs,
                workspace::get_doc,
                workspace::update_doc,
                workspace::delete_doc,
                workspace::list_audit,
                reports::dashboard,
                reports::incident_report,
                reports::change_report,
            ],
        )
}
