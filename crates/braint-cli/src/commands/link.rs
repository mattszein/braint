//! CLI handlers for link, unlink, links.

use crate::error::{CliError, Result};
use crate::output::OutputMode;
use braint_api::Client;
use braint_proto::{
    EntryId, LinkDirection, LinkRequest, ListLinksRequest, ListLinksResponse, METHOD_LINK,
    METHOD_LIST_LINKS, METHOD_UNLINK, UnlinkRequest,
};
use std::str::FromStr;
use uuid::Uuid;

fn parse_link_direction(s: &str) -> Result<LinkDirection> {
    LinkDirection::from_str(s).map_err(|_| {
        CliError::Daemon(format!(
            "unknown link type: '{s}' (valid: relates-to parent-of child-of blocks blocked-by)"
        ))
    })
}

fn parse_id(s: &str) -> Result<EntryId> {
    let uuid = Uuid::parse_str(s).map_err(|e| CliError::Daemon(format!("invalid UUID: {e}")))?;
    Ok(EntryId(uuid))
}

pub async fn link(
    from_id: &str,
    to_id: &str,
    link_type_str: &str,
    socket: &str,
    mode: &OutputMode,
) -> Result<()> {
    let from = parse_id(from_id)?;
    let to = parse_id(to_id)?;
    let dir = parse_link_direction(link_type_str)?;
    let (link_type, swap) = dir.to_canonical();
    let (req_from, req_to) = if swap { (to, from) } else { (from, to) };

    let client = Client::connect(socket)
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;
    let _resp: braint_proto::LinkResponse = client
        .send(
            METHOD_LINK,
            &LinkRequest {
                from: req_from,
                to: req_to,
                link_type,
            },
        )
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let _ = mode;
    println!("linked {from_id} → {to_id} [{dir}]");
    Ok(())
}

pub async fn unlink(
    from_id: &str,
    to_id: &str,
    link_type_str: &str,
    socket: &str,
    mode: &OutputMode,
) -> Result<()> {
    let from = parse_id(from_id)?;
    let to = parse_id(to_id)?;
    let dir = parse_link_direction(link_type_str)?;
    let (link_type, swap) = dir.to_canonical();
    let (req_from, req_to) = if swap { (to, from) } else { (from, to) };

    let client = Client::connect(socket)
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;
    let _resp: braint_proto::UnlinkResponse = client
        .send(
            METHOD_UNLINK,
            &UnlinkRequest {
                from: req_from,
                to: req_to,
                link_type,
            },
        )
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let _ = mode;
    println!("unlinked {from_id} ↛ {to_id} [{dir}]");
    Ok(())
}

pub async fn list_links(entry_id_str: &str, socket: &str, mode: &OutputMode) -> Result<()> {
    let entry_id = parse_id(entry_id_str)?;
    let client = Client::connect(socket)
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;
    let resp: ListLinksResponse = client
        .send(METHOD_LIST_LINKS, &ListLinksRequest { entry_id })
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let _ = mode;
    if resp.links.is_empty() {
        println!("no links");
        return Ok(());
    }
    for lnk in &resp.links {
        println!("{} → {} [{}]", lnk.from, lnk.to, lnk.link_type);
    }
    Ok(())
}
