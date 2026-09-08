/// Allow three times the MIDI meter's fall time for scheduling and observation.
/// Guarded against the meter constants by livemix's meter unit tests.
const SILENCE_WAIT: std::time::Duration = std::time::Duration::from_secs(15);
