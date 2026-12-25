use hugin_proto::Access;

/// What an engine lets a client's key do, and what the key is called in
/// the engine's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub name: String,
    pub access: Access,
}
