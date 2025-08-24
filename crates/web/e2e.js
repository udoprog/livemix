// this is a text fixture integrated into the application which allows the
// fixture to wait for specific events.

window.e2e = {
    responses: {},
    deferred: [],
    page: null,
    /**
     * Set that the given response has been received.
     *
     * @param {string} response The response that has been received.
     * @returns {void}
     */
    set_response: function(response) {
        let count = 0;

        // iterate through this.queue and notify any promises which are waiting for this event and removed it from the list.
        for (const item of this.deferred) {
            if (item.response === response) {
                item.resolve();
                count += 1;
            }
        }

        this.deferred = this.deferred.filter(item => item.response !== response);

        if (count === 0) {
            this.responses[response] = true;
        }
    },
    /**
     * Set that the given page has been fully loaded and can be interacted with.
     *
     * @param {string} page The page that has been fully loaded.
     * @returns {void}
     */
    set_page: function(page) {
        if (this.page === page) {
            return;
        }

        for (const item of this.deferred) {
            if (item.page === page) {
                item.resolve();
            }
        }

        this.deferred = this.deferred.filter(item => item.page !== page);
        this.page = page;
    },
    /**
     * Wait for the given page to be fully loaded.
     *
     * @param {string} page The page to wait for.
     * @param {function} resolve The function to call when the page is loaded.
     * @returns {void}
     */
    wait_page: function(page, resolve) {
        if (this.page === page) {
            resolve();
            return;
        }

        this.deferred.push({ resolve, page });
    },
    /**
     * Wait for the given response.
     */
    wait_response: function(response, resolve) {
        if (this.responses[response]) {
            delete this.responses[response];
            resolve();
            return;
        }

        this.deferred.push({ resolve, response });
    }
};
