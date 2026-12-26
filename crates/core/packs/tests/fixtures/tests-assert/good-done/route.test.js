const { Route } = require("./route");

// `done` fails the test when it is given an error, or never called.
it("works without handlers", function (done) {
  new Route("/").dispatch({ url: "/" }, {}, done);
});
