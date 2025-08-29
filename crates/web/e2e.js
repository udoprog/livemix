// this is a text fixture integrated into the application which allows the
// fixture to wait for specific events.

window.e2e = {
    __triggers: {},
    __defer: [],
    __page: null,
    /**
     * Set that the given response has been received.
     *
     * @param {string} response The response that has been received.
     * @returns {void}
     */
    trigger: function(response) {
        let remaining = (this.__triggers[response] || 0) + 1;
        let count = 0;

        // iterate through this.queue and notify any promises which are waiting for this event and removed it from the list.
        for (const item of this.__defer) {
            if (remaining === 0) {
                break;
            }

            if (item.resolve !== null && item.response === response) {
                item.resolve();
                item.resolve = null;
                remaining -= 1;
                count += 1;
            }
        }

        console.debug("trigger", {response, count, remaining});
        this.__defer = this.__defer.filter(item => item.resolve !== null);
        this.__triggers[response] = remaining;
    },
    /**
     * Set that the given page has been fully loaded and can be interacted with.
     *
     * @param {string} page The page that has been fully loaded.
     * @returns {void}
     */
    page: function(page) {
        if (this.__page === page) {
            return;
        }

        let count = 0;

        for (const item of this.__defer) {
            if (item.resolve !== null && item.page === page) {
                item.resolve();
                item.resolve = null;
                count += 1;
            }
        }

        console.debug("page", {page, count});
        this.__defer = this.__defer.filter(item => item.resolve !== null);
        this.__page = page;
    },
    /**
     * Wait for the given page to be fully loaded.
     *
     * @param {string} page The page to wait for.
     * @param {function} resolve The function to call when the page is loaded.
     * @returns {void}
     */
    wait_page: function(page, resolve) {
        console.debug("wait_page", {page, current: this.__page});

        if (this.__page === page) {
            resolve();
            return;
        }

        this.__defer.push({ resolve, page });
    },
    /**
     * Wait for the given response.
     */
    wait_trigger: function(response, resolve) {
        let count = this.__triggers[response] || 0;

        console.debug("wait_trigger", {response, count});

        if (count > 0) {
            resolve();
            this.__triggers[response] = count - 1;
            return;
        }

        this.__defer.push({ resolve, response });
    }
};
