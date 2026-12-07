use super::{decode_entry, encode_entry};
use application::{
    AiRunId, ChatCard, ChatCardId, ChatCardKind, ChatSequence, ChatTurnId, ChatTurnStatus,
    StoredAssistantAttachments, StoredAssistantReply, StoredChatContent, StoredChatEntry,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};

fn card(kind: ChatCardKind, id: &str) -> ChatCard {
    ChatCard::new(kind, ChatCardId::try_new(id).expect("카드 ID"))
}

fn reply_with(cards: Vec<ChatCard>) -> StoredChatEntry {
    StoredChatEntry::new(
        ChatSequence::new(2),
        Timestamp::from_parts(
            UnixSeconds::new(200),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각"),
        ChatTurnId::try_new("turn-1").expect("턴"),
        StoredChatContent::Assistant(StoredAssistantReply::new(
            AiRunId::try_new("run-1").expect("실행"),
            UntrustedText::try_new("답변").expect("글"),
            ChatTurnStatus::Completed,
            StoredAssistantAttachments {
                actual_model: None,
                sources: Vec::new(),
                cards,
            },
        )),
    )
}

fn cards_of(entry: &StoredChatEntry) -> Vec<ChatCard> {
    match entry.content() {
        StoredChatContent::Assistant(reply) => reply.cards().to_vec(),
        StoredChatContent::User(_) => Vec::new(),
    }
}

#[test]
fn stored_signal_and_proposal_cards_are_skipped_and_the_rest_of_the_reply_survives() {
    let encoded = encode_entry(&reply_with(vec![
        card(ChatCardKind::Holding, "card-1"),
        card(ChatCardKind::Quote, "card-2"),
        card(ChatCardKind::Holding, "card-3"),
    ]))
    .expect("인코딩");
    let retired = encoded
        .replacen("7:holding6:card-1", "6:signal6:card-1", 1)
        .replacen("7:holding6:card-3", "8:proposal6:card-3", 1);
    assert_ne!(retired, encoded, "옛 태그로 바꾼 저장분");
    let decoded = decode_entry(&retired).expect("옛 저장분도 읽힌다");
    assert_eq!(
        cards_of(&decoded),
        vec![card(ChatCardKind::Quote, "card-2")]
    );
}

#[test]
fn an_unknown_card_tag_is_still_invalid() {
    let encoded =
        encode_entry(&reply_with(vec![card(ChatCardKind::Holding, "card-1")])).expect("인코딩");
    let unknown = encoded.replacen("7:holding6:card-1", "7:unknown6:card-1", 1);
    assert_ne!(unknown, encoded);
    let _rejected = decode_entry(&unknown).expect_err("모르는 태그 거부");
}
