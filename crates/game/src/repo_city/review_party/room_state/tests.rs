use super::*;

const NEW_ENDPOINT_ENDPOINT: &str =
    "3333333333333333333333333333333333333333333333333333333333333333";
const IMPOSTOR_ENDPOINT: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const OTHER_ENDPOINT: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NEW_ENDPOINT: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
const OTHER_ENDPOINT_ENDPOINT: &str =
    "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const EXPIRED_ENDPOINT: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const REMOVED_ENDPOINT: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const PEER_ENDPOINT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HOST_ENDPOINT_ENDPOINT: &str =
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

const NOW: u64 = 10_000;

fn scope() -> Scope {
    Scope {
        room: "room-id".into(),
        comparison: "opaque-comparison-id".into(),
        authority: "room-authority".into(),
    }
}

#[test]
fn collaboration_accepts_only_the_host_transition_for_the_current_base() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite-2");
    let base = "a".repeat(40);
    let tip = "b".repeat(40);
    let start = Control::StartCollaboration {
        branch: "shared".into(),
        base: base.clone(),
    };
    assert_eq!(
        room.submit(&peer, 1, start.clone(), NOW),
        Err(RoomError::HostOnly)
    );
    room.submit(&host, 1, start, NOW).unwrap();
    let publish = |branch: &str| Control::PublishChange {
        branch: branch.into(),
        base: base.clone(),
        tip: tip.clone(),
    };
    assert_eq!(
        room.submit(&peer, 1, publish("shared-1"), NOW),
        Err(RoomError::Conflict)
    );
    room.submit(&peer, 1, publish("shared-2"), NOW).unwrap();
    let accept = |base: String| Control::AcceptChanges {
        base,
        tip: tip.clone(),
        included: vec![tip.clone()],
    };
    assert_eq!(
        room.submit(&peer, 2, accept(base.clone()), NOW),
        Err(RoomError::HostOnly)
    );
    assert_eq!(
        room.submit(&host, 2, accept("c".repeat(40)), NOW),
        Err(RoomError::Stale)
    );
    room.submit(&host, 2, accept(base), NOW).unwrap();
    let collaboration = room.snapshot().collaboration.unwrap();
    assert_eq!(collaboration.accepted, tip);
    assert!(collaboration.changes.is_empty());
}

fn room() -> (Room, Session) {
    let mut room = Room::open(scope(), HOST_ENDPOINT_ENDPOINT, NOW).unwrap();
    let (session, _) = room
        .connect(HOST_ENDPOINT_ENDPOINT, &room.host().clone(), NOW)
        .unwrap();
    (room, session)
}

fn join(room: &mut Room, host: &Session, account: &str, endpoint: &str, invite: &str) -> Session {
    room.invite(host, invite, account, NOW).unwrap();
    let member = room.admit(endpoint, invite, NOW).unwrap();
    room.connect(endpoint, &member, NOW).unwrap().0
}

fn pose(sequence: u64) -> Pose {
    Pose {
        sequence,
        position: [1., 2., 3.],
        forward: [0., 0., 1.],
    }
}

fn chat(id: &str) -> Control {
    Control::Chat {
        id: id.into(),
        text: "Shared message".into(),
    }
}

#[test]
fn reconnect_replaces_the_connection_and_restores_room_without_media_replay() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite");
    let focus = Anchor {
        path: "src/lib.rs".into(),
        side: Side::After,
        face: Face::Source,
        line: Some(12),
        end_line: None,
    };
    room.submit(
        &peer,
        1,
        Control::Focus {
            anchor: Some(focus.clone()),
        },
        NOW,
    )
    .unwrap();
    room.submit(
        &host,
        1,
        Control::Cue {
            anchor: focus.clone(),
        },
        NOW,
    )
    .unwrap();
    room.submit(&peer, 2, chat("message"), NOW).unwrap();
    room.submit(
        &host,
        2,
        Control::Sketch {
            title: "Sketch".into(),
            source: "# Board".into(),
            format: SketchFormat::Markdown,
        },
        NOW,
    )
    .unwrap();
    room.submit(
        &peer,
        3,
        Control::Voice {
            state: Voice {
                enabled: true,
                speaking: true,
                ..Voice::default()
            },
        },
        NOW,
    )
    .unwrap();
    room.submit_pose(&peer, pose(4), NOW).unwrap();

    let (replacement, snapshot) = room.connect(PEER_ENDPOINT, peer.member(), NOW + 1).unwrap();
    assert_eq!(snapshot.members.len(), 2);
    assert_eq!(
        snapshot
            .members
            .iter()
            .filter(|member| &member.key == peer.member())
            .count(),
        1
    );
    let member = snapshot
        .members
        .iter()
        .find(|member| &member.key == peer.member())
        .unwrap();
    assert_eq!(member.focus, Some(focus));
    assert_eq!(member.voice, Voice::default());
    assert_eq!((snapshot.chat.len(), snapshot.cues.len()), (1, 1));
    assert!(snapshot.sketch.is_some());
    assert!(room.take_poses(&host, NOW + 1).unwrap().is_empty());
    assert_eq!(room.disconnect(&peer, NOW + 1), Err(RoomError::Membership));
    assert_eq!(
        room.submit_pose(&replacement, pose(3), NOW + 1),
        Err(RoomError::Stale)
    );
    assert_eq!(
        room.submit(&replacement, 2, chat("message"), NOW + 1)
            .unwrap(),
        snapshot.chat[0].cursor
    );
    assert!(
        matches!(room.sync(&replacement, snapshot.cursor, NOW + 1), Ok(Sync::Events(events)) if events.is_empty())
    );
}

#[test]
fn removal_expiry_and_close_end_access_and_invalidate_invitations() {
    let (mut room, host) = room();
    let removed = join(&mut room, &host, "2", REMOVED_ENDPOINT, "remove-invite");
    let expired = join(&mut room, &host, "3", EXPIRED_ENDPOINT, "expire-invite");
    room.invite(&host, "unused", "2", NOW).unwrap();
    assert_eq!(room.close(&removed, NOW), Err(RoomError::HostOnly));
    room.remove(&host, "2", NOW).unwrap();
    assert_eq!(
        room.admit(OTHER_ENDPOINT_ENDPOINT, "unused", NOW),
        Err(RoomError::Access)
    );
    assert_eq!(
        room.connect(REMOVED_ENDPOINT, removed.member(), NOW).err(),
        Some(RoomError::Membership)
    );
    assert_eq!(
        room.submit_pose(&removed, pose(1), NOW),
        Err(RoomError::Membership)
    );

    let renewed_at = NOW + LEASE_MS - 60_000;
    room.renew(&host, renewed_at).unwrap();
    let deadline = NOW + LEASE_MS;
    assert_eq!(
        room.sync(&expired, 0, deadline).err(),
        Some(RoomError::Membership)
    );
    assert_eq!(
        room.connect(EXPIRED_ENDPOINT, expired.member(), deadline)
            .err(),
        Some(RoomError::Membership)
    );

    room.invite(&host, "close-invite", "4", deadline).unwrap();
    room.close(&host, deadline).unwrap();
    assert!(room.snapshot().closed);
    assert!(room.snapshot().members.is_empty());
    assert_eq!(
        room.admit(NEW_ENDPOINT, "close-invite", deadline),
        Err(RoomError::Closed)
    );
}

#[test]
fn congested_poses_coalesce_and_control_remains_ordered() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite");
    let after = room.snapshot().cursor;
    room.submit_pose(&peer, pose(1), NOW).unwrap();
    assert_eq!(room.take_poses(&host, NOW).unwrap()[0].pose.sequence, 1);
    for sequence in 2..=10_000 {
        room.submit_pose(&peer, pose(sequence), NOW + 1).unwrap();
    }
    assert_eq!(
        room.submit_pose(&peer, pose(999), NOW + 1),
        Err(RoomError::Stale)
    );
    let first = room.submit(&peer, 1, chat("one"), NOW + 1).unwrap();
    let second = room.submit(&host, 1, chat("two"), NOW + 1).unwrap();
    let Sync::Events(events) = room.sync(&host, after, NOW + 1).unwrap() else {
        panic!("expected replay")
    };
    assert_eq!(
        events.iter().map(|event| event.cursor).collect::<Vec<_>>(),
        [first, second]
    );
    assert!(room.take_poses(&host, NOW + 1).unwrap().is_empty());
    let latest = room.take_poses(&host, NOW + 50).unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].pose.sequence, 10_000);
    assert!(room.take_poses(&host, NOW + 100).unwrap().is_empty());
}

#[test]
fn room_invitation_is_single_use_revocable_and_expires() {
    let (mut room, host) = room();
    room.invite(&host, "invite", "2", NOW).unwrap();
    assert_eq!(
        room.admit(HOST_ENDPOINT_ENDPOINT, "invite", NOW),
        Err(RoomError::Access)
    );
    let admitted = room.admit(PEER_ENDPOINT, "invite", NOW).unwrap();
    assert_eq!(admitted.account, "2");
    assert_eq!(
        room.admit(OTHER_ENDPOINT, "invite", NOW),
        Err(RoomError::Access)
    );
    assert_eq!(
        room.connect(OTHER_ENDPOINT, &admitted, NOW).err(),
        Some(RoomError::Membership)
    );

    room.invite(&host, "revoked", "3", NOW).unwrap();
    room.revoke_invite(&host, "revoked", NOW).unwrap();
    assert_eq!(
        room.admit(OTHER_ENDPOINT, "revoked", NOW),
        Err(RoomError::Access)
    );

    room.invite(&host, "expired", "3", NOW).unwrap();
    room.renew(&host, NOW + LEASE_MS - 1).unwrap();
    room.renew(&host, NOW + INVITATION_MS - 3).unwrap();
    assert_eq!(
        room.admit(OTHER_ENDPOINT, "expired", NOW + INVITATION_MS),
        Err(RoomError::Access)
    );
}

#[test]
fn host_can_reconnect_within_grace_and_absence_closes_the_room() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite");
    room.disconnect(&host, NOW).unwrap();
    let (host, snapshot) = room
        .connect(
            HOST_ENDPOINT_ENDPOINT,
            host.member(),
            NOW + HOST_GRACE_MS - 1,
        )
        .unwrap();
    assert_eq!(snapshot.members.len(), 2);
    room.disconnect(&host, NOW + HOST_GRACE_MS).unwrap();
    assert_eq!(
        room.sync(&peer, 0, NOW + 2 * HOST_GRACE_MS).err(),
        Some(RoomError::Closed)
    );
    assert_eq!(
        room.connect(
            HOST_ENDPOINT_ENDPOINT,
            host.member(),
            NOW + 2 * HOST_GRACE_MS
        )
        .err(),
        Some(RoomError::Closed)
    );
}

#[test]
fn stale_and_unconfirmed_poses_fail_across_routes_and_replacements() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite");
    let mut view = RoomView::new(scope(), host.member().clone());
    view.install_verified(room.snapshot(), NOW, NOW + AUTHORITY_FRESH_MS, NOW)
        .unwrap();
    let packet = |session: &Session, sequence| PeerPose {
        from: session.member().clone(),
        pose: pose(sequence),
    };
    view.accept_pose(PEER_ENDPOINT, &packet(&peer, 20), NOW)
        .unwrap();
    view.suspend();
    assert_eq!(
        view.accept_pose(PEER_ENDPOINT, &packet(&peer, 21), NOW),
        Err(RoomError::Membership)
    );

    let (peer, snapshot) = room.connect(PEER_ENDPOINT, peer.member(), NOW + 1).unwrap();
    view.install_verified(snapshot, NOW + 1, NOW + 1 + AUTHORITY_FRESH_MS, NOW + 1)
        .unwrap();
    assert_eq!(
        view.accept_pose(PEER_ENDPOINT, &packet(&peer, 19), NOW + 1),
        Err(RoomError::Stale)
    );
    assert_eq!(
        view.accept_pose(IMPOSTOR_ENDPOINT, &packet(&peer, 21), NOW + 1),
        Err(RoomError::Membership)
    );
    assert_eq!(
        view.accept_pose(
            PEER_ENDPOINT,
            &packet(&peer, 21),
            NOW + 1 + AUTHORITY_FRESH_MS
        ),
        Err(RoomError::Membership)
    );
}

#[test]
fn a_new_endpoint_generation_resets_pose_order_and_replaces_old_access() {
    let (mut room, host) = room();
    let peer = join(&mut room, &host, "2", PEER_ENDPOINT, "invite");
    let mut view = RoomView::new(scope(), host.member().clone());
    let snapshot = room.snapshot();
    view.install_verified(snapshot.clone(), NOW, NOW + AUTHORITY_FRESH_MS, NOW)
        .unwrap();
    let old = PeerPose {
        from: peer.member().clone(),
        pose: pose(42),
    };
    view.accept_pose(PEER_ENDPOINT, &old, NOW).unwrap();
    let replacement = join(&mut room, &host, "2", NEW_ENDPOINT_ENDPOINT, "new-invite");
    assert_ne!(peer.member(), replacement.member());
    assert_eq!(room.snapshot().members.len(), 2);
    assert_eq!(room.sync(&peer, 0, NOW).err(), Some(RoomError::Membership));

    view.install_verified(room.snapshot(), NOW, NOW + AUTHORITY_FRESH_MS, NOW)
        .unwrap();
    assert_eq!(
        view.install_verified(snapshot, NOW, NOW + AUTHORITY_FRESH_MS, NOW),
        Err(RoomError::Stale)
    );
    assert_eq!(
        view.accept_pose(PEER_ENDPOINT, &old, NOW),
        Err(RoomError::Membership)
    );
    view.accept_pose(
        NEW_ENDPOINT_ENDPOINT,
        &PeerPose {
            from: replacement.member().clone(),
            pose: pose(1),
        },
        NOW,
    )
    .unwrap();
}

#[test]
fn control_replay_has_a_byte_budget_and_snapshot_replaces_evicted_history() {
    let (mut room, host) = room();
    let after = room.snapshot().cursor;
    let text = "\0".repeat(4096);
    for sequence in 1..=64 {
        room.submit(
            &host,
            sequence,
            Control::Chat {
                id: sequence.to_string(),
                text: text.clone(),
            },
            NOW,
        )
        .unwrap();
    }
    let Sync::Snapshot(snapshot) = room.sync(&host, after, NOW).unwrap() else {
        panic!("expected snapshot fallback")
    };
    let encoded = snapshot.encode().unwrap();
    assert_eq!(Snapshot::decode(&encoded), Ok(snapshot.clone()));
    assert_eq!(snapshot.chat.len(), 7);
    let Sync::Events(events) = room.sync(&host, snapshot.cursor - 2, NOW).unwrap() else {
        panic!("expected replay")
    };
    assert_eq!(
        events.iter().map(|event| event.cursor).collect::<Vec<_>>(),
        [snapshot.cursor - 1, snapshot.cursor]
    );
    assert_eq!(
        room.submit(&host, 0, chat("old"), NOW),
        Err(RoomError::Stale)
    );
    assert_eq!(
        Snapshot::decode(&vec![0; SNAPSHOT_BYTES + 1]),
        Err(RoomError::Capacity)
    );
}

#[test]
fn frame_header_rejects_foreign_stream_roles_and_payloads_over_lane_budget() {
    let header = FrameKind::Pose.header(256).unwrap();
    assert_eq!(FrameKind::Pose.payload_len(&header), Some(256));
    assert_eq!(FrameKind::Control.payload_len(&header), None);
    assert_eq!(
        FrameKind::Pose.payload_len(&header[..header.len() - 1]),
        None
    );
    assert!(FrameKind::Pose.header(257).is_none());
    let mut oversized = header;
    oversized[HEADER_BYTES - 1] = 1;
    assert_eq!(FrameKind::Pose.payload_len(&oversized), None);
}
