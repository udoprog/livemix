Buses should be specified either with a kind or with a given number of channels.

When routing a bus, you route in ports to its channels on one end. And outputs on the other. They should be separate routing matrices.

This require a data model change, where bus_links only specify inputs to the bus. Another table would be needed to route outputs.

Inputs have everything that channels have but no effect chain. The bus mix has everything including effects and is routed to output ports.
-
graph_links are only visible in Inputs and Outputs when the external nodes and ports exist. They should always be visible so that they can be removed.