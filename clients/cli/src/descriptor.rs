use prost_reflect::{DescriptorPool, DynamicMessage, Value};
use std::sync::LazyLock;

static POOL: LazyLock<DescriptorPool> = LazyLock::new(|| {
    DescriptorPool::decode(
        include_bytes!(concat!(env!("OUT_DIR"), "/client_descriptor.bin")).as_slice(),
    )
    .expect("client descriptors")
});

pub fn pool() -> &'static DescriptorPool {
    &POOL
}

pub fn option(options: &DynamicMessage, name: &str) -> Value {
    let extension = POOL
        .get_extension_by_name(&format!("releash.client.v1.{name}"))
        .expect("protocol option");
    options.get_extension(&extension).into_owned()
}

pub fn client_service() -> prost_reflect::ServiceDescriptor {
    POOL.get_service_by_name("releash.client.v1.ClientService")
        .expect("ClientService descriptor")
}

/// この CLI の protocol を返す。`ClientService` を定義する proto の file option `protocol` の値である。
pub fn protocol() -> u32 {
    option(&client_service().parent_file().options(), "protocol")
        .as_u32()
        .filter(|version| *version != 0)
        .expect("nonzero protocol file option")
}
