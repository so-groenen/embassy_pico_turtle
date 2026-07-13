use embassy_sync::{blocking_mutex::raw::{CriticalSectionRawMutex}, pubsub::{PubSubChannel, Publisher, Subscriber}, signal::Signal};

use crate::modules::{types::{SensorData, WifiStatus, WifiCommand,DisplayCommand}};


// This file contails inter-task communications channels: PublishSubscribe channels & Signals (non-buffering channel)

// WifiStatus: Commands Signal and Status PubSub
const WIFI_SUB: usize = 2;
const WIFI_PUB: usize = 1;
const WIFI_CAP: usize = 1;

//ThreadModeRawMutex for singlecore, CriticalSectionRawMutex for multicore!

pub type WifiStatusPubSub  = PubSubChannel<CriticalSectionRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
pub type WifiStatusSub     = Subscriber<'static,CriticalSectionRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
pub type WifiStatusPub     = Publisher<'static,CriticalSectionRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
pub type WifiCommandSignal = Signal<CriticalSectionRawMutex, WifiCommand>;
pub type Core1SuccessSignal = Signal<CriticalSectionRawMutex, bool>;
 
// Sensor PubSub
const MAX_SUB: usize     = 2;
const MAX_PUB: usize     = 1;
const MAX_CAP: usize     = 4;

pub type SensorPubSub        = PubSubChannel<CriticalSectionRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;
pub type SensorSubscriber    = Subscriber<'static,CriticalSectionRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;
pub type SensorPublisher     = Publisher<'static,CriticalSectionRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;

// Display Commands:
pub type DisplayCommandSignal   = Signal<CriticalSectionRawMutex, DisplayCommand>;