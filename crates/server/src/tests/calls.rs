use super::*;

#[tokio::test]
async fn starting_a_second_dm_preserves_the_first_call() {
    let server = TestServer::start().await;
    let (token, caller) = server.register("Deniz").await;
    let (_, first) = server.register("Can").await;
    let (_, second) = server.register("Ece").await;
    let mut client = server.ws(&token).await;
    client.next_event("init").await;
    let mut convos = Vec::new();
    for partner in [first, second] {
        server.insert_friendship(caller, partner, "accepted").await;
        client
            .send(json!({"type":"openDm", "userId":partner}))
            .await;
        convos.push(client.next_event("convoUpdated").await["convo"]["id"].clone());
    }
    client
        .send(json!({"type":"callStart", "convoId":convos[0]}))
        .await;
    let first_call = client.next_event("callUpdated").await["call"]["id"].clone();
    client
        .send(json!({"type":"callStart", "convoId":convos[1]}))
        .await;
    assert!(client.next_event("error").await["message"]
        .as_str()
        .unwrap()
        .contains("görüşmedesin"));
    client
        .send(json!({"type":"callLeave", "convoId":convos[0], "callId":first_call}))
        .await;
    assert!(client.next_event("callUpdated").await["call"].is_null());
    client
        .send(json!({"type":"callStart", "convoId":convos[1]}))
        .await;
    assert_eq!(client.next_event("callUpdated").await["convoId"], convos[1]);
}

#[tokio::test]
async fn dm_call_rings_joins_and_writes_one_history_entry() {
    let server = TestServer::start().await;
    let (alice_token, alice_id) = server.register("Ayse").await;
    let (bob_token, bob_id) = server.register("Bora").await;
    server.insert_friendship(alice_id, bob_id, "accepted").await;
    let mut alice = server.ws(&alice_token).await;
    let mut bob = server.ws(&bob_token).await;
    alice.next_event("init").await;
    bob.next_event("init").await;
    alice
        .send(json!({"type": "openDm", "userId": bob_id}))
        .await;
    let convo = alice.next_event("convoUpdated").await["convo"]["id"].clone();
    alice
        .send(json!({"type": "callStart", "convoId": convo}))
        .await;
    let started = alice.next_event("callUpdated").await;
    let ring = bob.next_event("callRing").await;
    let call = ring["callId"].clone();
    assert_eq!(started["call"]["id"], call);
    assert_eq!(ring["callerId"], alice_id);

    bob.send(json!({"type": "callJoin", "convoId": convo, "callId": "stale-call"}))
        .await;
    bob.send(json!({"type": "callReject", "convoId": convo, "callId": call}))
        .await;
    assert_eq!(bob.next_event("callRingDismissed").await["callId"], call);
    alice.no_event("callUpdated", 150).await;

    bob.send(json!({"type": "callAccept", "convoId": convo, "callId": call}))
        .await;
    alice.no_event("callUpdated", 150).await;
    bob.send(json!({"type": "callJoin", "convoId": convo, "callId": call}))
        .await;
    let joined = alice.next_event("callUpdated").await;
    assert_eq!(joined["call"]["participants"].as_array().unwrap().len(), 2);

    bob.send(json!({"type": "callLeave", "convoId": convo, "callId": call}))
        .await;
    let remaining = alice.next_event("callUpdated").await;
    assert_eq!(
        remaining["call"]["participants"].as_array().unwrap().len(),
        1
    );
    alice
        .send(json!({"type": "callLeave", "convoId": convo, "callId": call}))
        .await;
    assert!(alice.next_event("callUpdated").await["call"].is_null());
    let message = alice.next_event("message").await["message"].clone();
    assert_eq!(message["kind"], "call");
    let text: Value = serde_json::from_str(message["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["ended"], true);
    alice
        .send(json!({"type": "callLeave", "convoId": convo, "callId": call}))
        .await;
    alice.no_event("message", 150).await;
}
